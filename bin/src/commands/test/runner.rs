//! Drives the test mission: load every file, then run each matching test one at a time

use std::{
    collections::VecDeque,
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
    errors: Vec<ScriptError>,
}

enum Phase {
    WaitingForArma,
    Loading { file: usize, since: Instant },
    Running(Running),
    Done,
}

struct State {
    phase: Phase,
    next_file: usize,
    queue: VecDeque<(usize, String)>,
    /// Number of tests that matched the filters
    matched: usize,
    first_run: Option<Instant>,
    results: Vec<TestResult>,
    codes: Vec<Arc<dyn Code>>,
}

pub struct TestRunner {
    files: Vec<TestFile>,
    filters: Vec<String>,
    skip: Vec<String>,
    timeout: u32,
    state: Mutex<State>,
}

impl TestRunner {
    #[must_use]
    pub fn new(
        files: Vec<TestFile>,
        filters: Vec<String>,
        skip: Vec<String>,
        timeout: u32,
    ) -> Self {
        Self {
            files,
            filters,
            skip,
            timeout,
            state: Mutex::new(State {
                phase: Phase::WaitingForArma,
                next_file: 0,
                queue: VecDeque::new(),
                matched: 0,
                first_run: None,
                results: Vec::new(),
                codes: Vec::new(),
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
        });
        vec![message]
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
        for error in running.errors {
            let location = locate::locate(ctx, &error.file, error.line, &error.snippet);
            state.codes.push(TestScriptError::code(
                full.clone(),
                error,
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
        if outcome != Outcome::NotLaunched && !matches!(state.phase, Phase::Done) {
            let running = match &state.phase {
                Phase::Running(running) => Some(self.full_name(running.file, &running.name)),
                Phase::Loading { file, .. } => {
                    Some(format!("loading {}", self.files[*file].display))
                }
                _ => None,
            };
            let not_run = state.queue.len();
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
        if matches!(state.phase, Phase::Done) && state.matched == 0 {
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
        self.handle(ctx, &mut self.state(), msg)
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
            fromarma::Test::Ready => {
                if matches!(state.phase, Phase::WaitingForArma) {
                    return self.advance(state);
                }
            }
            fromarma::Test::Loaded { file, tests } => {
                if let Phase::Loading { file: loading, .. } = state.phase
                    && self.file_index(&file) == Some(loading)
                {
                    self.loaded(state, loading, tests);
                    return self.advance(state);
                }
                warn!("Unexpected load of {file}");
            }
            fromarma::Test::LoadFailed { file, error } => {
                if let Phase::Loading { file: loading, .. } = state.phase
                    && self.file_index(&file) == Some(loading)
                {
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
            fromarma::Test::Failure(failure) => match &mut state.phase {
                Phase::Running(running) => running.failures.push(failure),
                Phase::Loading { file, .. } => {
                    let file = *file;
                    let at = locate::failure_frames(ctx, &failure.stack)
                        .into_iter()
                        .next();
                    self.load_failed(
                        state,
                        file,
                        String::from("assertion called outside of a test"),
                        at,
                    );
                }
                _ => warn!("Assertion failed outside of a test: {failure:?}"),
            },
            fromarma::Test::ScriptError(error) => match &mut state.phase {
                Phase::Running(running) => running.errors.push(error),
                Phase::Loading { file, .. } => {
                    let file = *file;
                    let at = locate::locate(ctx, &error.file, error.line, &error.snippet);
                    self.load_failed(
                        state,
                        file,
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
                    self.finish(ctx, state, running, timed_out);
                    return self.advance(state);
                }
                debug!("Ignoring finish of {file} {name}, it is not running");
            }
        }
        Vec::new()
    }

    fn watchdog(&self, ctx: &Context, state: &mut State) -> Vec<toarma::Message> {
        match &state.phase {
            Phase::Loading { file, since } if since.elapsed() > LOAD_TIMEOUT => {
                let file = *file;
                self.load_failed(state, file, String::from("timed out while loading"), None);
                self.advance(state)
            }
            Phase::Running(running) => {
                let stalled = running.started.map_or_else(
                    || running.sent.elapsed() > START_TIMEOUT,
                    |(started, timeout)| {
                        started.elapsed() > Duration::from_secs_f64(timeout.max(0.0)) + GRACE
                    },
                );
                if stalled
                    && let Phase::Running(running) =
                        std::mem::replace(&mut state.phase, Phase::Done)
                {
                    warn!("Arma did not report the end of `{}`", running.name);
                    self.finish(ctx, state, running, true);
                    return self.advance(state);
                }
                Vec::new()
            }
            _ => Vec::new(),
        }
    }
}
