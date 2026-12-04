// Arma only runs on x64 Windows and Linux, so the extension, and its tests, are empty anywhere else
#![cfg(all(target_arch = "x86_64", not(target_os = "macos")))]

use std::net::TcpStream;
use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant};

use arma_rs::{Context, ContextState, Extension, Value, arma};
use hemtt_common::arma::control::{
    self, PORT,
    fromarma::{self, Control, Message},
    toarma,
};

mod photoshoot;
mod test;

/// How long to try connecting to HEMTT before giving up
///
/// HEMTT listens before it launches Arma, so failing to connect for this long means
/// HEMTT is gone, it was stopped or gave up waiting, and nothing will ever drive this Arma
const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);

#[arma]
fn init() -> Extension {
    let ext = Extension::build()
        .command("mission", mission)
        .command("log", log)
        .group("photoshoot", photoshoot::group())
        .group("test", test::group())
        .finish();
    let ctx = ext.context();
    let (send, recv) = std::sync::mpsc::channel::<Message>();
    ctx.global().set(send);
    std::thread::spawn(move || connection(&ctx, recv));
    ext
}

/// Connect to HEMTT, then relay messages in both directions
///
/// Messages sent before the connection is made are buffered in the channel.
/// If the connection to HEMTT is lost, Arma is closed, there is no way to
/// continue without it, and leaving Arma open would leave an orphaned process.
fn connection(ctx: &Context, recv: Receiver<Message>) {
    let start = Instant::now();
    let stream = loop {
        match TcpStream::connect(("127.0.0.1", PORT)) {
            Ok(stream) => break stream,
            Err(e) if start.elapsed() > CONNECT_TIMEOUT => {
                println!("unable to connect to HEMTT, closing Arma: {e}");
                std::process::exit(1);
            }
            Err(_) => std::thread::sleep(Duration::from_secs(1)),
        }
    };
    let _ = stream.set_nodelay(true);
    let mut reader = match stream.try_clone() {
        Ok(reader) => reader,
        Err(e) => {
            println!("failed to clone HEMTT socket: {e}");
            return;
        }
    };
    let mut writer = stream;
    std::thread::spawn(move || {
        for message in recv {
            if let Err(e) = write_message(&mut writer, &message) {
                println!("failed to send message to HEMTT: {e}");
                break;
            }
        }
    });
    loop {
        match read_message(&mut reader) {
            Ok(Some(message)) => dispatch(ctx, message),
            Ok(None) => {}
            Err(e) => {
                println!("lost connection to HEMTT: {e}");
                std::process::exit(0);
            }
        }
    }
}

/// Read a single length prefixed message
///
/// Returns `Ok(None)` if the message could not be parsed, the stream is still usable
fn read_message(socket: &mut TcpStream) -> std::io::Result<Option<toarma::Message>> {
    match control::read(socket)? {
        Ok(message) => Ok(Some(message)),
        Err((e, _)) => {
            println!("failed to parse message from HEMTT: {e}");
            Ok(None)
        }
    }
}

fn write_message(socket: &mut TcpStream, message: &fromarma::Message) -> std::io::Result<()> {
    control::write(socket, message)
}

fn dispatch(ctx: &Context, message: toarma::Message) {
    let result = match message {
        toarma::Message::Control(toarma::Control::Exit) => {
            std::process::exit(0);
        }
        toarma::Message::Photoshoot(photoshoot) => match photoshoot {
            toarma::Photoshoot::Weapon(weapon) => {
                ctx.callback_data("hemtt_ps_items", "weapon_add", weapon)
            }
            toarma::Photoshoot::Vehicle(vehicle) => {
                ctx.callback_data("hemtt_ps_items", "vehicle_add", vehicle)
            }
            toarma::Photoshoot::Preview(class) => {
                ctx.callback_data("hemtt_ps_previews", "add", class)
            }
            toarma::Photoshoot::PreviewRun => ctx.callback_null("hemtt_ps_previews", "run"),
            toarma::Photoshoot::Done => ctx.callback_null("hemtt_ps", "done"),
        },
        toarma::Message::Test(test) => match test {
            toarma::Test::Load(file) => ctx.callback_data("hemtt_test", "load", file),
            toarma::Test::Run {
                file,
                name,
                timeout,
            } => ctx.callback_data(
                "hemtt_test",
                "run",
                Value::Array(vec![
                    Value::String(file),
                    Value::String(name),
                    Value::Number(f64::from(timeout)),
                ]),
            ),
        },
    };
    if let Err(e) = result {
        println!("callback failed: {e}");
    }
}

/// Queue a message to be sent to HEMTT
pub fn send(ctx: &Context, message: Message) {
    let Some(sender) = ctx.global().get::<Sender<Message>>() else {
        println!("no connection to HEMTT, dropping {message:?}");
        return;
    };
    if let Err(e) = sender.send(message) {
        println!("failed to queue message for HEMTT: {e}");
    }
}

#[allow(clippy::needless_pass_by_value)]
fn mission(ctx: Context, mission: String) {
    send(&ctx, Message::Control(Control::Mission(mission)));
}

#[allow(clippy::needless_pass_by_value)]
fn log(ctx: Context, level: String, message: String) {
    let level = match level.as_str() {
        "trace" => fromarma::Level::Trace,
        "debug" => fromarma::Level::Debug,
        "info" => fromarma::Level::Info,
        "warn" => fromarma::Level::Warn,
        "error" => fromarma::Level::Error,
        _ => {
            println!("Unknown log level: {level}");
            fromarma::Level::Info
        }
    };
    send(&ctx, Message::Log(level, message));
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::time::Duration;

    use super::PORT as HEMTT_TCP_PORT;

    use arma_rs::{Value, testing::Result};
    use hemtt_common::arma::control::{fromarma, toarma};

    fn read(socket: &mut TcpStream) -> fromarma::Message {
        let mut len = [0u8; 4];
        socket.read_exact(&mut len).expect("read length");
        let mut buf = vec![0u8; u32::from_le_bytes(len) as usize];
        socket.read_exact(&mut buf).expect("read message");
        serde_json::from_slice(&buf).expect("parse message")
    }

    fn write(socket: &mut TcpStream, message: &toarma::Message) {
        let message = serde_json::to_vec(message).expect("serialize");
        let len = u32::try_from(message.len()).expect("length");
        socket.write_all(&len.to_le_bytes()).expect("write length");
        socket.write_all(&message).expect("write message");
    }

    #[test]
    fn relays_test_messages() {
        // HEMTT listens on a fixed port, skip if something else (like HEMTT) is using it
        let Ok(listener) = TcpListener::bind(("127.0.0.1", HEMTT_TCP_PORT)) else {
            eprintln!("port {HEMTT_TCP_PORT} is in use, skipping");
            return;
        };
        let ext = super::init().testing();

        let (_, code) = ext.call("test:ready", None);
        assert_eq!(code, 0);
        let (mut socket, _) = listener.accept().expect("extension connects");
        socket
            .set_read_timeout(Some(Duration::from_secs(5)))
            .expect("timeout");
        assert!(matches!(
            read(&mut socket),
            fromarma::Message::Test(fromarma::Test::Ready)
        ));

        // HEMTT -> Arma, as an ExtensionCallback
        write(
            &mut socket,
            &toarma::Message::Test(toarma::Test::Run {
                file: String::from("\\z\\tag\\addons\\main\\tests\\math.sqf"),
                name: String::from("adds"),
                timeout: 30,
            }),
        );
        let result = ext.callback_handler(
            |name, func, data| {
                if name == "hemtt_test" && func == "run" {
                    Result::Ok(data)
                } else {
                    Result::Continue
                }
            },
            Duration::from_secs(5),
        );
        let Result::<Option<Value>, ()>::Ok(Some(data)) = result else {
            panic!("expected a run callback");
        };
        assert_eq!(
            data,
            Value::Array(vec![
                Value::String(String::from("\\z\\tag\\addons\\main\\tests\\math.sqf")),
                Value::String(String::from("adds")),
                Value::Number(30.0),
            ])
        );

        // Arma -> HEMTT, values are formatted with `str`, so an empty string is no value
        let (_, code) = ext.call(
            "test:fail",
            Some(
                ["\"assertEq\"", "\"\"", "\"0\"", "\"\"\"text\"\"\""]
                    .map(String::from)
                    .to_vec(),
            ),
        );
        assert_eq!(code, 0);
        let fromarma::Message::Test(fromarma::Test::Failure(failure)) = read(&mut socket) else {
            panic!("expected a failure");
        };
        assert_eq!(failure.kind, "assertEq");
        assert_eq!(failure.message, "");
        assert_eq!(failure.left.as_deref(), Some("0"));
        assert_eq!(failure.right.as_deref(), Some("\"text\""));

        let (_, code) = ext.call(
            "test:loaded",
            Some(vec![
                String::from("\"\\z\\tag\\addons\\main\\tests\\math.sqf\""),
                String::from("[\"adds\",\"fails\"]"),
            ]),
        );
        assert_eq!(code, 0);
        let fromarma::Message::Test(fromarma::Test::Loaded { tests, .. }) = read(&mut socket)
        else {
            panic!("expected loaded");
        };
        assert_eq!(tests, vec!["adds", "fails"]);

        // The extension closes the process when HEMTT disconnects, as Arma should close
        // without it. Keep the connection open so the test harness can finish.
        std::mem::forget(socket);
    }
}
