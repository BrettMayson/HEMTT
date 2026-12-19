//! Drives the test mission: load every file, then run each matching test one at a time

use std::{
    collections::{HashSet, VecDeque},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

use hemtt_common::arma::control::{
    fromarma::{self, Failure, ScriptError},
    toarma,
};
use hemtt_workspace::{WorkspacePath, reporting::Code};

use crate::{
    context::Context,
    controller::{Action, AutotestMission, Outcome},
};

use super::{
    error::{
        bcte1_assertion_failed::AssertionFailed, bcte2_script_error::TestScriptError,
        bcte3_timed_out::TimedOut, bcte4_load_failed::LoadFailed, bcte5_arma_closed::ArmaClosed,
        bcte6_tests_failed::TestsFailed, bcte7_no_tests::NoTests,
        bcte8_arma_unresponsive::ArmaUnresponsive,
    },
    locate::{self, Location},
    output,
};

/// How long a file may take to load before it is skipped
const LOAD_TIMEOUT: Duration = Duration::from_secs(60);
/// How long Arma has to start a test after being asked to
const START_TIMEOUT: Duration = Duration::from_secs(30);
/// How long past its own timeout a test may take to report back, before HEMTT gives up on it
const GRACE: Duration = Duration::from_secs(10);
/// How long Arma has to start the test mission, once it has connected
const READY_TIMEOUT: Duration = Duration::from_mins(5);
/// How long Arma may go without a heartbeat before it is considered frozen
const UNRESPONSIVE: Duration = Duration::from_secs(60);
/// How long without a heartbeat means Arma is frozen, when a test is also overdue
const HEARTBEAT_STALE: Duration = Duration::from_secs(5);
/// How many times in a row Arma may fail to report on a test, before HEMTT stops sending more
const MAX_STALLS: usize = 2;
/// The most distinct failures or errors kept for one test or file, a test that errors
/// every frame would otherwise report thousands
const MAX_PROBLEMS: usize = 10;

/// How long Arma has to look through the markers of the coverage
const COVERAGE_TIMEOUT: Duration = Duration::from_mins(2);
/// Loading this file makes the mission report the coverage instead, see [`TestRunner::advance`]
const COVERAGE: &str = "hemtt_coverage";

const MISSION: &str = "hemtt_test.VR";

#[derive(Debug, Clone)]
pub struct TestFile {
    /// The path Arma loads the file from, `\z\tag\addons\main\tests\math.sqf`
    pub game_path: String,
    /// The name tests in the file are prefixed with, `main::math`
    pub display: String,
    pub path: WorkspacePath,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Passed,
    Failed,
    TimedOut,
}

#[derive(Debug, Clone)]
pub struct TestResult {
    pub name: String,
    pub status: Status,
    pub duration: Duration,
}

struct Running {
    file: usize,
    name: String,
    sent: Instant,
    /// When Arma started the test, and the timeout it is using
    started: Option<(Instant, f64)>,
    failures: Vec<Failure>,
    /// Distinct script errors, with how many times each occurred
    errors: Vec<(ScriptError, usize)>,
    /// Failures and errors not kept, past [`MAX_PROBLEMS`]
    dropped: usize,
}

impl Running {
    fn failure(&mut self, failure: Failure) {
        let key = failure_key(&failure);
        if self.failures.iter().any(|f| failure_key(f) == key) {
            return;
        }
        if self.failures.len() >= MAX_PROBLEMS {
            self.dropped += 1;
            return;
        }
        self.failures.push(failure);
    }

    fn error(&mut self, error: ScriptError) {
        if let Some((_, count)) = self.errors.iter_mut().find(|(e, _)| same_error(e, &error)) {
            *count += 1;
            return;
        }
        if self.errors.len() >= MAX_PROBLEMS {
            self.dropped += 1;
            return;
        }
        self.errors.push((error, 1));
    }
}

/// What makes two failures the same: kind, message, left, right, and the stack locations
type FailureKey<'a> = (
    &'a str,
    &'a str,
    Option<&'a str>,
    Option<&'a str>,
    Vec<(&'a str, u32)>,
);

/// What makes two failures the same, for de-duplication
fn failure_key(failure: &Failure) -> FailureKey<'_> {
    (
        &failure.kind,
        &failure.message,
        failure.left.as_deref(),
        failure.right.as_deref(),
        failure
            .stack
            .iter()
            .map(|f| (f.file.as_str(), f.line))
            .collect(),
    )
}

fn same_error(a: &ScriptError, b: &ScriptError) -> bool {
    a.file.eq_ignore_ascii_case(&b.file) && a.line == b.line && a.message == b.message
}

/// A problem while loading a file, with how many times it occurred
struct LoadProblem {
    reason: String,
    at: Option<Location>,
    count: usize,
}

enum Phase {
    /// Connected, waiting for the test mission to start
    WaitingForArma {
        since: Option<Instant>,
    },
    Loading {
        file: usize,
        since: Instant,
        problems: Vec<LoadProblem>,
    },
    Running(Running),
    /// Every test has run, waiting for the coverage
    Coverage {
        since: Instant,
    },
    Done,
}

struct State {
    phase: Phase,
    /// The last heartbeat from Arma, none until the first
    alive: Option<Instant>,
    /// Tests in a row that Arma did not report the end of
    stalls: usize,
    /// Why the run was stopped early, if it was
    aborted: Option<String>,
    next_file: usize,
    queue: VecDeque<(usize, String)>,
    /// Number of tests that matched the filters
    matched: usize,
    first_run: Option<Instant>,
    results: Vec<TestResult>,
    codes: Vec<Arc<dyn Code>>,
    /// The markers of the coverage that the game reached, none until it reported them
    reached: Option<HashSet<usize>>,
}

pub struct TestRunner {
    files: Vec<TestFile>,
    filters: Vec<String>,
    skip: Vec<String>,
    timeout: u32,
    /// The number of markers, if the coverage is measured
    markers: Option<usize>,
    state: Mutex<State>,
}

impl TestRunner {
    #[must_use]
    pub fn new(
        files: Vec<TestFile>,
        filters: Vec<String>,
        skip: Vec<String>,
        timeout: u32,
        markers: Option<usize>,
    ) -> Self {
        Self {
            files,
            filters,
            skip,
            timeout,
            markers,
            state: Mutex::new(State {
                phase: Phase::WaitingForArma { since: None },
                alive: None,
                stalls: 0,
                aborted: None,
                next_file: 0,
                queue: VecDeque::new(),
                matched: 0,
                first_run: None,
                results: Vec::new(),
                codes: Vec::new(),
                reached: None,
            }),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether a test's full name is selected by the filters
    fn selected(&self, name: &str) -> bool {
        (self.filters.is_empty() || self.filters.iter().any(|f| name.contains(f.as_str())))
            && !self.skip.iter().any(|s| name.contains(s.as_str()))
    }

    fn file_index(&self, game_path: &str) -> Option<usize> {
        self.files
            .iter()
            .position(|f| f.game_path.eq_ignore_ascii_case(game_path))
    }

    fn full_name(&self, file: usize, name: &str) -> String {
        format!("{}::{name}", self.files[file].display)
    }

    /// Move on to the next file to load, or the next test to run
    fn advance(&self, state: &mut State) -> Vec<toarma::Message> {
        if state.next_file < self.files.len() {
            let file = state.next_file;
            state.next_file += 1;
            debug!("Loading {}", self.files[file].game_path);
            state.phase = Phase::Loading {
                file,
                since: Instant::now(),
                problems: Vec::new(),
            };
            return vec![toarma::Message::Test(toarma::Test::Load(
                self.files[file].game_path.clone(),
            ))];
        }
        if state.first_run.is_none() && state.matched > 0 {
            output::starting(state.matched, self.files.len());
            state.first_run = Some(Instant::now());
        }
        let Some((file, name)) = state.queue.pop_front() else {
            if let Some(markers) = self.markers
                && state.matched > 0
            {
                state.phase = Phase::Coverage {
                    since: Instant::now(),
                };
                // sent like any other file, so the extension in the game doesn't need to
                // know about coverage
                return vec![toarma::Message::Test(toarma::Test::Load(format!(
                    "{COVERAGE}:{markers}"
                )))];
            }
            state.phase = Phase::Done;
            return Vec::new();
        };
        let message = toarma::Message::Test(toarma::Test::Run {
            file: self.files[file].game_path.clone(),
            name: name.clone(),
            timeout: self.timeout,
        });
        state.phase = Phase::Running(Running {
            file,
            name,
            sent: Instant::now(),
            started: None,
            failures: Vec::new(),
            errors: Vec::new(),
            dropped: 0,
        });
        vec![message]
    }

    /// Stop because Arma is frozen, the running test timed out if Arma started it,
    /// otherwise it did not run
    fn stop_frozen(&self, ctx: &Context, state: &mut State, reason: String) {
        if let Phase::Running(running) = std::mem::replace(&mut state.phase, Phase::Done) {
            if running.started.is_some() {
                self.finish(ctx, state, running, true);
            } else {
                state.queue.push_front((running.file, running.name));
            }
        }
        self.abort(state, reason);
    }

    /// Stop running tests, Arma can not be relied on to run any more
    fn abort(&self, state: &mut State, reason: String) {
        error!("{reason}, stopping");
        if let Phase::Loading { file, problems, .. } =
            std::mem::replace(&mut state.phase, Phase::Done)
        {
            self.report_load_problems(state, file, problems);
            // files that were never loaded
            state.next_file = self.files.len();
        }
        state.aborted = Some(reason);
    }

    /// Record a problem with the file being loaded
    fn load_problem(state: &mut State, reason: String, at: Option<Location>) {
        let Phase::Loading { problems, .. } = &mut state.phase else {
            return;
        };
        if let Some(problem) = problems.iter_mut().find(|p| {
            p.reason == reason
                && match (&p.at, &at) {
                    (Some(a), Some(b)) => a.path == b.path && a.span == b.span,
                    (None, None) => true,
                    _ => false,
                }
        }) {
            problem.count += 1;
        } else if problems.len() < MAX_PROBLEMS {
            problems.push(LoadProblem {
                reason,
                at,
                count: 1,
            });
        }
    }

    fn report_load_problems(&self, state: &mut State, file: usize, problems: Vec<LoadProblem>) {
        for problem in problems {
            let reason = if problem.count > 1 {
                format!("{} ({} times)", problem.reason, problem.count)
            } else {
                problem.reason
            };
            self.load_failed(state, file, reason, problem.at);
        }
    }

    fn loaded(&self, state: &mut State, file: usize, tests: Vec<String>) {
        trace!("{} registered {:?}", self.files[file].game_path, tests);
        for name in tests {
            if self.selected(&self.full_name(file, &name)) {
                state.queue.push_back((file, name));
                state.matched += 1;
            }
        }
    }

    fn load_failed(&self, state: &mut State, file: usize, reason: String, at: Option<Location>) {
        let location = at.or_else(|| locate::locate_test(&self.files[file].path, ""));
        state.codes.push(LoadFailed::code(
            self.files[file]
                .path
                .as_str()
                .trim_start_matches('/')
                .to_string(),
            reason,
            location,
        ));
    }

    /// Record the result of the running test
    fn finish(&self, ctx: &Context, state: &mut State, running: Running, timed_out: bool) {
        let full = self.full_name(running.file, &running.name);
        let duration = running.sent.elapsed();
        let status = if timed_out {
            Status::TimedOut
        } else if running.failures.is_empty() && running.errors.is_empty() {
            Status::Passed
        } else {
            Status::Failed
        };
        output::result(status, duration, &full);
        if running.dropped > 0 {
            warn!(
                "`{full}` had {} more failures or errors that are not shown",
                running.dropped
            );
        }
        let test_location = || locate::locate_test(&self.files[running.file].path, &running.name);
        for failure in running.failures {
            let frames = locate::failure_frames(ctx, &failure.stack);
            state.codes.push(AssertionFailed::code(
                full.clone(),
                failure,
                frames,
                test_location(),
            ));
        }
        for (error, count) in running.errors {
            let location = locate::locate(ctx, &error.file, error.line, &error.snippet);
            state.codes.push(TestScriptError::code(
                full.clone(),
                error,
                count,
                location,
                test_location(),
            ));
        }
        if timed_out {
            let seconds = running
                .started
                .map_or_else(|| f64::from(self.timeout), |(_, timeout)| timeout);
            state
                .codes
                .push(TimedOut::code(full.clone(), seconds, test_location()));
        }
        state.results.push(TestResult {
            name: full,
            status,
            duration,
        });
    }

    /// Finish the run, returning the codes to report
    pub fn complete(&self, outcome: Outcome) -> Vec<Arc<dyn Code>> {
        let mut state = self.state();
        if outcome == Outcome::NotConnected {
            state.codes.push(ArmaUnresponsive::not_connected());
        } else if let Some(reason) = state.aborted.take() {
            let not_run = state.queue.len();
            state.codes.push(ArmaUnresponsive::code(reason, not_run));
        } else if outcome != Outcome::NotLaunched && !matches!(state.phase, Phase::Done) {
            let running = match &state.phase {
                Phase::Running(running) => Some(self.full_name(running.file, &running.name)),
                Phase::Loading { file, .. } => {
                    Some(format!("loading {}", self.files[*file].display))
                }
                _ => None,
            };
            let not_run = state.queue.len();
            if let Phase::Loading { file, problems, .. } =
                std::mem::replace(&mut state.phase, Phase::Done)
            {
                self.report_load_problems(&mut state, file, problems);
            }
            state.codes.push(ArmaClosed::code(running, not_run));
        }
        let failed = state
            .results
            .iter()
            .filter(|r| r.status != Status::Passed)
            .map(|r| r.name.clone())
            .collect::<Vec<_>>();
        let passed = state.results.len() - failed.len();
        let elapsed = state.first_run.map_or_default(|s| s.elapsed());
        if matches!(state.phase, Phase::Done) && state.matched == 0 && state.codes.is_empty() {
            state.codes.push(NoTests::code(
                !self.filters.is_empty() || !self.skip.is_empty(),
            ));
        } else if failed.is_empty() && state.codes.is_empty() {
            output::passed(passed, elapsed);
        } else if !failed.is_empty() {
            output::failed(passed, failed.len(), elapsed);
            state.codes.push(TestsFailed::code(failed, passed));
        }
        std::mem::take(&mut state.codes)
    }

    #[must_use]
    pub fn results(&self) -> Vec<TestResult> {
        self.state().results.clone()
    }

    /// The markers of the coverage the game reached, if it reported them
    #[must_use]
    pub fn reached(&self) -> Option<HashSet<usize>> {
        self.state().reached.clone()
    }

    /// Pretend time has passed, for the watchdog
    #[cfg(test)]
    pub fn age(&self, by: Duration) {
        let past = |t: Instant| t.checked_sub(by).unwrap_or(t);
        let mut state = self.state();
        state.alive = state.alive.map(past);
        match &mut state.phase {
            Phase::WaitingForArma { since } => *since = since.map(past),
            Phase::Loading { since, .. } | Phase::Coverage { since } => *since = past(*since),
            Phase::Running(running) => {
                running.sent = past(running.sent);
                running.started = running.started.map(|(t, timeout)| (past(t), timeout));
            }
            Phase::Done => {}
        }
    }
}

impl Action for Arc<TestRunner> {
    fn missions(&self, _ctx: &Context) -> Vec<(String, AutotestMission)> {
        vec![(
            String::from("hemtt_test"),
            AutotestMission::Internal(String::from(MISSION)),
        )]
    }

    fn incoming(&self, ctx: &Context, msg: fromarma::Message) -> Vec<toarma::Message> {
        let fromarma::Message::Test(msg) = msg else {
            return Vec::new();
        };
        let mut state = self.state();
        // any message shows Arma is running, the heartbeat covers the time between them
        state.alive = Some(Instant::now());
        let out = self.handle(ctx, &mut state, msg);
        drop(state);
        out
    }

    /// Give up on files and tests that Arma has stopped responding about
    fn outgoing(&self, ctx: &Context) -> Vec<toarma::Message> {
        self.watchdog(ctx, &mut self.state())
    }

    fn finished(&self) -> bool {
        matches!(self.state().phase, Phase::Done)
    }
}

impl TestRunner {
    fn handle(
        &self,
        ctx: &Context,
        state: &mut State,
        msg: fromarma::Test,
    ) -> Vec<toarma::Message> {
        match msg {
            fromarma::Test::Alive => {}
            fromarma::Test::Ready => {
                if matches!(state.phase, Phase::WaitingForArma { .. }) {
                    return self.advance(state);
                }
            }
            fromarma::Test::Loaded { file, tests } if file == COVERAGE => {
                if matches!(state.phase, Phase::Coverage { .. }) {
                    state.reached = Some(
                        tests
                            .iter()
                            .flat_map(|ids| ids.split(','))
                            .filter_map(|id| id.parse().ok())
                            .collect(),
                    );
                    state.phase = Phase::Done;
                }
            }
            fromarma::Test::Loaded { file, tests } => {
                if let Phase::Loading { file: loading, .. } = state.phase
                    && self.file_index(&file) == Some(loading)
                    && let Phase::Loading { problems, .. } =
                        std::mem::replace(&mut state.phase, Phase::Done)
                {
                    // tests are still run if there were errors, they may have all registered
                    self.report_load_problems(state, loading, problems);
                    self.loaded(state, loading, tests);
                    return self.advance(state);
                }
                warn!("Unexpected load of {file}");
            }
            fromarma::Test::LoadFailed { file, error } => {
                if let Phase::Loading { file: loading, .. } = state.phase
                    && self.file_index(&file) == Some(loading)
                    && let Phase::Loading { problems, .. } =
                        std::mem::replace(&mut state.phase, Phase::Done)
                {
                    self.report_load_problems(state, loading, problems);
                    self.load_failed(state, loading, error, None);
                    return self.advance(state);
                }
                warn!("Unexpected load failure of {file}: {error}");
            }
            fromarma::Test::Started {
                file,
                name,
                timeout,
            } => {
                if let Phase::Running(running) = &mut state.phase
                    && self.file_index(&file) == Some(running.file)
                    && running.name == name
                {
                    running.started = Some((Instant::now(), timeout));
                }
            }
            // Problems while loading are collected until the file reports it is loaded,
            // a file can error many times, and must not move on to the next file
            fromarma::Test::Failure(failure) => match &mut state.phase {
                Phase::Running(running) => running.failure(failure),
                Phase::Loading { .. } => {
                    let at = locate::failure_frames(ctx, &failure.stack)
                        .into_iter()
                        .next();
                    Self::load_problem(
                        state,
                        String::from("assertion called outside of a test"),
                        at,
                    );
                }
                _ => warn!("Assertion failed outside of a test: {failure:?}"),
            },
            fromarma::Test::ScriptError(error) => match &mut state.phase {
                Phase::Running(running) => running.error(error),
                Phase::Loading { .. } => {
                    let at = locate::locate(ctx, &error.file, error.line, &error.snippet);
                    Self::load_problem(
                        state,
                        format!("script error: {}", error.message.trim()),
                        at,
                    );
                }
                _ => {
                    if locate::locate(ctx, &error.file, error.line, &error.snippet).is_some() {
                        warn!(
                            "Script error outside of a test, at {}:{}: {}",
                            error.file, error.line, error.message
                        );
                    }
                }
            },
            fromarma::Test::Finished {
                file,
                name,
                timed_out,
            } => {
                let is_current = matches!(&state.phase, Phase::Running(running)
                    if self.file_index(&file) == Some(running.file) && running.name == name);
                if is_current
                    && let Phase::Running(running) =
                        std::mem::replace(&mut state.phase, Phase::Done)
                {
                    state.stalls = 0;
                    self.finish(ctx, state, running, timed_out);
                    return self.advance(state);
                }
                debug!("Ignoring finish of {file} {name}, it is not running");
            }
        }
        Vec::new()
    }

    fn watchdog(&self, ctx: &Context, state: &mut State) -> Vec<toarma::Message> {
        if matches!(state.phase, Phase::Done) {
            return Vec::new();
        }
        // A frozen Arma will never finish the test it is on, there is no point waiting
        // for every remaining test to time out
        if let Some(alive) = state.alive
            && alive.elapsed() > UNRESPONSIVE
        {
            self.stop_frozen(
                ctx,
                state,
                format!(
                    "Arma has not responded for {} seconds",
                    UNRESPONSIVE.as_secs()
                ),
            );
            return Vec::new();
        }
        match &mut state.phase {
            Phase::WaitingForArma { since } => {
                // the controller only asks once Arma has connected
                let since = *since.get_or_insert_with(Instant::now);
                if since.elapsed() > READY_TIMEOUT {
                    state.phase = Phase::Done;
                    self.abort(
                        state,
                        format!(
                            "the test mission did not start within {} seconds of Arma connecting",
                            READY_TIMEOUT.as_secs()
                        ),
                    );
                }
                Vec::new()
            }
            Phase::Loading { since, .. } if since.elapsed() > LOAD_TIMEOUT => {
                if let Phase::Loading { file, problems, .. } =
                    std::mem::replace(&mut state.phase, Phase::Done)
                {
                    self.report_load_problems(state, file, problems);
                    self.load_failed(state, file, String::from("timed out while loading"), None);
                }
                self.advance(state)
            }
            Phase::Running(running) => {
                let stalled = running.started.map_or_else(
                    || running.sent.elapsed() > START_TIMEOUT,
                    |(started, timeout)| {
                        started.elapsed() > Duration::from_secs_f64(timeout.max(0.0)) + GRACE
                    },
                );
                // Arma is frozen if the heartbeat stopped too, sending another test is pointless
                if stalled
                    && state
                        .alive
                        .is_some_and(|alive| alive.elapsed() > HEARTBEAT_STALE)
                {
                    let name = running.name.clone();
                    self.stop_frozen(
                        ctx,
                        state,
                        format!("Arma stopped responding while `{name}` was running"),
                    );
                    return Vec::new();
                }
                if stalled
                    && let Phase::Running(running) =
                        std::mem::replace(&mut state.phase, Phase::Done)
                {
                    warn!("Arma did not report the end of `{}`", running.name);
                    self.finish(ctx, state, running, true);
                    state.stalls += 1;
                    if state.stalls >= MAX_STALLS {
                        self.abort(
                            state,
                            format!(
                                "Arma did not report the end of {} tests in a row",
                                state.stalls
                            ),
                        );
                        return Vec::new();
                    }
                    return self.advance(state);
                }
                Vec::new()
            }
            Phase::Coverage { since } if since.elapsed() > COVERAGE_TIMEOUT => {
                state.phase = Phase::Done;
                Vec::new()
            }
            _ => Vec::new(),
        }
    }
}
