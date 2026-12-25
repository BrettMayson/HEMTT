use rayon::iter::{IntoParallelRefIterator, ParallelIterator};

use crate::error::Error;

use crate::report::Report;
use crate::{
    context::Context,
    modules::{self, Module, pbo::Collapse},
};

pub struct Executor {
    ctx: Context,
    modules: Vec<Box<dyn Module>>,
    collapse: Collapse,
    stages: Vec<&'static str>,
}

impl Executor {
    #[must_use]
    pub fn new(ctx: Context) -> Self {
        Self {
            ctx,
            modules: Vec::new(),
            collapse: Collapse::Yes,
            stages: Vec::new(),
        }
    }

    #[must_use]
    pub const fn ctx(&self) -> &Context {
        &self.ctx
    }

    #[must_use]
    pub fn into_ctx(self) -> Context {
        self.ctx
    }

    pub const fn collapse(&mut self, collpase: Collapse) {
        self.collapse = collpase;
    }

    pub fn add_module(&mut self, module: Box<dyn Module>) {
        self.modules.push(module);
    }

    /// The exeuctor will run the `init` phases
    pub fn init(&mut self) {
        self.stages.push("init");
    }

    /// The exeuctor will run the `check` phases
    pub fn check(&mut self) {
        self.stages.push("check");
    }

    /// The exeuctor will run the `build` phases
    pub fn build(&mut self, write: bool) {
        self.stages.push("pre_build");
        if write {
            self.stages.push("build");
            self.stages.push("post_build");
        }
    }

    /// The exeuctor will run the `release` phases
    pub fn release(&mut self, archive: bool) {
        self.stages.push("pre_release");
        if archive {
            self.stages.push("archive");
        }
        self.stages.push("post_release");
    }

    /// Run the build stages, retaining release stages for a subsequent `run`.
    /// Publishing uses this boundary to include a newly assigned Workshop ID before metadata stamping, signing, archiving, and release hooks.
    pub(crate) fn run_build(&mut self) -> Result<Report, Error> {
        let boundary = self
            .stages
            .iter()
            .position(|stage| *stage == "pre_release")
            .unwrap_or(self.stages.len());
        let release = self.stages.split_off(boundary);
        let result = self.run();
        self.stages = release;
        result
    }

    /// Execute the `run` phase
    ///
    /// # Errors
    /// [`Error`] depending on the modules
    /// # Panics
    pub fn run(&mut self) -> Result<Report, Error> {
        self.modules
            .sort_by(|a, b| a.priority().partial_cmp(&b.priority()).expect("ok"));
        let mut report = Report::new();
        for stage in self.stages.clone() {
            report.merge(match stage {
                "init" => self.run_modules("init")?,
                "check" => self.check_modules()?,
                "pre_build" => self.run_modules("pre_build")?,
                "build" => {
                    trace!("phase: build (start)");
                    let report = modules::pbo::build(&self.ctx, self.collapse)?;
                    trace!("phase: build (done)");
                    report
                }
                "post_build" => self.run_modules("post_build")?,
                "pre_release" => self.run_modules("pre_release")?,
                "archive" => {
                    trace!("phase: archive (start)");
                    self.run_modules("archive")?;
                    let report = modules::archive::release(&self.ctx)?;
                    trace!("phase: archive (done)");
                    report
                }
                "post_release" => self.run_modules("post_release")?,
                _ => unreachable!(),
            });
            if report.failed() {
                break;
            }
        }
        Ok(report)
    }

    /// Run the `check` phase, the modules don't depend on each other in it
    ///
    /// What is reported is the same as when they run in order, up to the first that fails.
    /// Those that ask the user something are last.
    fn check_modules(&self) -> Result<Report, Error> {
        let check = |module: &dyn Module| {
            trace!("phase: check ({}) (start)", module.name());
            let result = module.check(&self.ctx);
            trace!("phase: check ({}) (done)", module.name());
            result
        };
        let (asking, others): (Vec<_>, Vec<_>) =
            self.modules.iter().partition(|module| module.asks());
        let checked: Vec<_> = others
            .par_iter()
            .map(|module| check(module.as_ref()))
            .collect();
        let mut report = Report::new();
        // not run before the others are merged, there is nothing to ask when one of them failed
        for result in checked
            .into_iter()
            .chain(asking.iter().map(|module| check(module.as_ref())))
        {
            report.merge(result?);
            if report.failed() {
                break;
            }
        }
        Ok(report)
    }

    fn run_modules(&mut self, phase: &str) -> Result<Report, Error> {
        let mut report = Report::new();
        for module in &mut self.modules {
            trace!("phase: {} ({}) (start)", phase, module.name());
            report.merge(match phase {
                "init" => module.init(&self.ctx)?,
                "pre_build" => module.pre_build(&self.ctx)?,
                "post_build" => module.post_build(&self.ctx)?,
                "pre_release" => module.pre_release(&self.ctx)?,
                "archive" => module.archive(&self.ctx)?,
                "post_release" => module.post_release(&self.ctx)?,
                _ => unreachable!(),
            });
            if report.failed() {
                trace!("phase: {} ({}) (failed)", phase, module.name());
                break;
            }
            trace!("phase: {} ({}) (done)", phase, module.name());
        }
        Ok(report)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    use hemtt_workspace::reporting::{Code, Severity};

    use super::Executor;
    use crate::{
        context::{Context, PreservePrevious},
        error::Error,
        modules::Module,
        report::Report,
    };

    struct Failure(&'static str);
    impl Code for Failure {
        fn ident(&self) -> &'static str {
            self.0
        }
        fn severity(&self) -> Severity {
            Severity::Error
        }
        fn message(&self) -> String {
            String::new()
        }
    }

    struct Check {
        name: &'static str,
        fails: bool,
        asks: bool,
        /// How many checks are done
        done: Arc<AtomicUsize>,
        /// How many were done when this started
        before: Arc<AtomicUsize>,
    }
    impl Module for Check {
        fn name(&self) -> &'static str {
            self.name
        }
        fn asks(&self) -> bool {
            self.asks
        }
        fn check(&self, _: &Context) -> Result<Report, Error> {
            self.before
                .store(self.done.load(Ordering::SeqCst), Ordering::SeqCst);
            let mut report = Report::new();
            if self.fails {
                report.push(Arc::new(Failure(self.name)));
            }
            self.done.fetch_add(1, Ordering::SeqCst);
            Ok(report)
        }
    }

    /// Run checks, returns what failed, and how many were done when the one that asks started
    fn run(checks: &[(&'static str, bool, bool)]) -> (Vec<&'static str>, Option<usize>) {
        const NOT_STARTED: usize = usize::MAX;
        let _directory = hemtt_test::directory::TemporaryDirectory::new();
        fs_err::create_dir_all(".hemtt").expect("create");
        fs_err::write(
            ".hemtt/project.toml",
            "name = \"Test\"\nprefix = \"tst\"\n[version]\nmajor = 1\nminor = 0\npatch = 0\ngit_hash = 0\n",
        )
        .expect("write");
        fs_err::create_dir_all("addons").expect("create");
        let ctx = Context::new(None, PreservePrevious::Remove, false).expect("context");
        let mut executor = Executor::new(ctx);
        let done = Arc::new(AtomicUsize::new(0));
        let asked = Arc::new(AtomicUsize::new(NOT_STARTED));
        for (name, fails, asks) in checks {
            executor.add_module(Box::new(Check {
                name,
                fails: *fails,
                asks: *asks,
                done: done.clone(),
                before: if *asks { asked.clone() } else { Arc::default() },
            }));
        }
        executor.check();
        let report = executor.run().expect("no error");
        let failed = report.errors().iter().map(|code| code.ident()).collect();
        let asked = asked.load(Ordering::SeqCst);
        (failed, (asked != NOT_STARTED).then_some(asked))
    }

    #[test]
    fn only_the_first_failure_is_reported() {
        let (failed, _) = run(&[("a", false, false), ("b", true, false), ("c", true, false)]);
        assert_eq!(failed, ["b"]);
    }

    #[test]
    fn asks_after_the_other_checks() {
        let (failed, asked) = run(&[("a", false, true), ("b", false, false), ("c", false, false)]);
        assert_eq!(failed, [""; 0]);
        assert_eq!(asked, Some(2));
    }

    #[test]
    fn does_not_ask_when_a_check_failed() {
        let (failed, asked) = run(&[("a", true, true), ("b", true, false)]);
        assert_eq!(failed, ["b"]);
        assert_eq!(asked, None);
    }
}
