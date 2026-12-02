//! Messages to control Arma from HEMTT
//!
//! Messages are JSON, each prefixed with its length as a little endian `u32`

use std::io::{Read, Write};

/// TCP port for communication between HEMTT and Arma 3
/// Using port 21337 (HEMTT backwards in leet speak)
pub const PORT: u16 = 21337;

/// The longest message either side will accept, in bytes
///
/// Anything longer is from a broken or foreign client, reading it would allocate the
/// length it claims
pub const MAX_MESSAGE_LEN: usize = 16 * 1024 * 1024;

/// Write a length prefixed message
///
/// # Errors
/// If the message can not be serialized, is longer than [`MAX_MESSAGE_LEN`], or can not be written
pub fn write<T: serde::Serialize>(socket: &mut impl Write, message: &T) -> std::io::Result<()> {
    let message = serde_json::to_vec(message).map_err(std::io::Error::other)?;
    if message.len() > MAX_MESSAGE_LEN {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!(
                "message is {} bytes, the limit is {MAX_MESSAGE_LEN}",
                message.len()
            ),
        ));
    }
    let len = u32::try_from(message.len()).map_err(std::io::Error::other)?;
    // one write, so the length and message can not be split by a concurrent writer
    let mut buf = Vec::with_capacity(4 + message.len());
    buf.extend_from_slice(&len.to_le_bytes());
    buf.extend_from_slice(&message);
    socket.write_all(&buf)?;
    socket.flush()
}

/// Read a length prefixed message
///
/// Returns `Ok(Err(_))` if the message could not be parsed, the stream is still usable
///
/// # Errors
/// If the stream is closed or fails, or the message is longer than [`MAX_MESSAGE_LEN`],
/// after which the stream can not be used
pub fn read<T: serde::de::DeserializeOwned>(
    socket: &mut impl Read,
) -> std::io::Result<Result<T, (serde_json::Error, Vec<u8>)>> {
    let mut len_buf = [0u8; 4];
    socket.read_exact(&mut len_buf)?;
    let len = u32::from_le_bytes(len_buf) as usize;
    if len > MAX_MESSAGE_LEN {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("message is {len} bytes, the limit is {MAX_MESSAGE_LEN}"),
        ));
    }
    let mut buf = vec![0u8; len];
    socket.read_exact(&mut buf)?;
    Ok(serde_json::from_slice(&buf).map_err(|e| (e, buf)))
}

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
        /// Sent every second while the mission is running, so HEMTT can tell a frozen Arma
        /// from a slow test
        Alive,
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

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::{MAX_MESSAGE_LEN, fromarma, read, write};

    #[test]
    fn round_trip() {
        let mut buf = Vec::new();
        write(&mut buf, &fromarma::Message::Test(fromarma::Test::Ready)).expect("write");
        let mut cursor = Cursor::new(buf);
        let message = read::<fromarma::Message>(&mut cursor).expect("read");
        assert!(matches!(
            message,
            Ok(fromarma::Message::Test(fromarma::Test::Ready))
        ));
        assert!(
            read::<fromarma::Message>(&mut cursor).is_err(),
            "end of stream"
        );
    }

    #[test]
    fn unparsable_message_keeps_stream() {
        let mut buf = Vec::new();
        write(&mut buf, &"not a message").expect("write");
        write(&mut buf, &fromarma::Message::Test(fromarma::Test::Ready)).expect("write");
        let mut cursor = Cursor::new(buf);
        assert!(
            read::<fromarma::Message>(&mut cursor)
                .expect("read")
                .is_err()
        );
        assert!(
            read::<fromarma::Message>(&mut cursor)
                .expect("read")
                .is_ok()
        );
    }

    #[test]
    fn oversized_length_is_rejected_before_reading() {
        let len = u32::try_from(MAX_MESSAGE_LEN + 1).expect("fits");
        let mut cursor = Cursor::new(len.to_le_bytes().to_vec());
        let err = read::<fromarma::Message>(&mut cursor).expect_err("too long");
        assert_eq!(err.kind(), std::io::ErrorKind::InvalidData);
        let mut cursor = Cursor::new(u32::MAX.to_le_bytes().to_vec());
        assert!(read::<fromarma::Message>(&mut cursor).is_err());
    }
}
