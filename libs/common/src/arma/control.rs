//! Messages to control Arma from HEMTT

pub mod toarma {
    use serde::{Deserialize, Serialize};

    #[derive(Debug, Serialize, Deserialize)]
    pub enum Message {
        Control(Control),
        Photoshoot(Photoshoot),
        Test(Test),
    }

    #[derive(Debug, Serialize, Deserialize)]
    pub enum Control {
        Exit,
    }

    #[derive(Debug, Serialize, Deserialize)]
    pub enum Photoshoot {
        Weapon(String),
        Vehicle(String),
        Preview(String),
        PreviewRun,
        Done,
    }

    #[derive(Debug, Serialize, Deserialize)]
    pub enum Test {
        /// Compile a test file and collect the tests it registers
        Load(String),
        /// Run a single test from a loaded file
        Run {
            file: String,
            name: String,
            /// Timeout in seconds, used when the test does not set its own
            timeout: u32,
        },
    }
}

pub mod fromarma {
    use serde::{Deserialize, Serialize};

    #[derive(Debug, Serialize, Deserialize)]
    pub enum Level {
        Trace,
        Debug,
        Info,
        Warn,
        Error,
    }

    #[derive(Debug, Serialize, Deserialize)]
    pub enum Message {
        Control(Control),
        Photoshoot(Photoshoot),
        Test(Test),
        Log(Level, String),
    }

    #[derive(Debug, Serialize, Deserialize)]
    pub enum Control {
        Mission(String),
    }

    #[derive(Debug, Serialize, Deserialize)]
    pub enum Photoshoot {
        ItemsReady,
        Weapon(String),
        WeaponUnsupported(String),
        Vehicle(String),
        VehicleUnsupported(String),

        PreviewsReady,
        PreviewsDone,
    }

    #[derive(Debug, Serialize, Deserialize)]
    pub enum Test {
        /// The test mission is ready to load files
        Ready,
        /// A test file was compiled, and registered these tests
        Loaded { file: String, tests: Vec<String> },
        /// A test file could not be compiled
        LoadFailed { file: String, error: String },
        /// A test started running, with the timeout it will use, in seconds
        Started {
            file: String,
            name: String,
            timeout: f64,
        },
        /// An assertion failed in the running test
        Failure(Failure),
        /// A script error occurred while a test was running
        ScriptError(ScriptError),
        /// A test finished running
        Finished {
            file: String,
            name: String,
            timed_out: bool,
        },
    }

    #[derive(Debug, Clone, Serialize, Deserialize)]
    pub struct Failure {
        /// The assertion that failed, `assert`, `assertEq`, `assertNotEq`, `fail`
        pub kind: String,
        /// The message given to the assertion, may be empty
        pub message: String,
        /// The left (actual) value, formatted with `str`, if the assertion has one
        pub left: Option<String>,
        /// The right (expected) value, formatted with `str`, if the assertion has one
        pub right: Option<String>,
        /// The SQF call stack at the time of the failure, empty if Arma did not provide one
        pub stack: Vec<StackFrame>,
    }

    #[derive(Debug, Clone, Serialize, Deserialize)]
    pub struct StackFrame {
        /// The file the frame is in, as Arma sees it, `\z\tag\addons\main\tests\file.sqf`
        pub file: String,
        /// The line number in the file, before preprocessing
        pub line: u32,
        /// The `scopeName` of the frame
        pub scope: String,
        /// The statement being executed, from the preprocessed file
        pub snippet: String,
    }

    #[derive(Debug, Clone, Serialize, Deserialize)]
    pub struct ScriptError {
        pub message: String,
        pub file: String,
        pub line: u32,
        /// The statement the error occurred in, from the preprocessed file
        pub snippet: String,
    }
}
