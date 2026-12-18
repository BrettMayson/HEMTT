//! Control Arma from HEMTT
//!
//! HEMTT launches Arma with the `@hemtt` mod and an autotest config listing the missions
//! the actions need. The `hemtt_comm` extension connects back over TCP, and messages are
//! exchanged as length prefixed JSON, see [`hemtt_common::arma::control`].

use std::{
    net::{TcpListener, TcpStream},
    path::Path,
    process::Child,
    sync::mpsc::{Receiver, Sender},
    time::{Duration, Instant},
};

use hemtt_common::{
    arma::control::{self, PORT, fromarma, toarma},
    config::LaunchOptions,
};

use crate::{
    commands::launch::{LaunchArgs, launcher::Launcher},
    context::Context,
    error::Error,
    report::Report,
};

mod action;
mod process;
mod profile;

use process::ArmaProcess;

/// How often actions are polled for outgoing messages
const TICK: Duration = Duration::from_millis(100);

/// How long Arma has to start and connect, from being launched
///
/// The extension connects in the test mission's preInit, after Arma has loaded every mod.
/// On Linux Arma is launched through Steam, so HEMTT can not tell if it never started.
const CONNECT_TIMEOUT: Duration = Duration::from_mins(10);
/// When to warn that Arma is taking a long time to connect
const CONNECT_WARN: Duration = Duration::from_mins(2);
/// How long Steam has to start Arma, on platforms where HEMTT can see the process
const NOT_STARTED: Duration = Duration::from_mins(3);
/// How long Arma may go without writing to its log while starting, before it is considered stuck
///
/// Arma has been seen to deadlock while loading animations under Proton
const STARTUP_STALL: Duration = Duration::from_mins(3);

pub use action::Action;
pub use profile::AutotestMission;

/// Why the controller stopped
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// Arma was not launched, the report explains why
    NotLaunched,
    /// Every action finished, and Arma was told to close
    Finished,
    /// Arma closed, or the connection to it was lost
    Disconnected,
    /// Arma did not connect to HEMTT, it may not have started
    NotConnected,
}

enum Event {
    Message(String, fromarma::Message),
    Disconnected,
}

#[derive(Default)]
pub struct Controller {
    pub actions: Vec<Box<dyn action::Action>>,
}

impl Controller {
    #[must_use]
    pub fn new() -> Self {
        Self { actions: vec![] }
    }

    pub fn add_action(&mut self, action: Box<dyn action::Action>) {
        self.actions.push(action);
    }

    /// Run the controller
    ///
    /// # Errors
    /// - [`Error::Io`] if profile files cannot be written to disk in the temporary directory
    /// - [`Error::Io`] if there is an issue with the local socket
    pub fn run(
        self,
        ctx: &Context,
        launch_args: &LaunchArgs,
        launch_options: &LaunchOptions,
    ) -> Result<(Report, Outcome), Error> {
        let missions = self
            .actions
            .iter()
            .flat_map(|action| action.missions(ctx))
            .collect::<Vec<_>>();
        profile::setup(ctx)?;
        profile::autotest(ctx, &missions)?;
        // bind before launching, so Arma can never try to connect before HEMTT is listening
        let listener = match TcpListener::bind(("127.0.0.1", PORT)) {
            Ok(listener) => listener,
            Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => {
                return Err(Error::ControllerPortInUse(PORT));
            }
            Err(e) => return Err(e.into()),
        };
        let (report, child) = launch(ctx, launch_args, launch_options)?;
        let Some(child) = child else {
            return Ok((report, Outcome::NotLaunched));
        };
        let mut child = ArmaProcess::new(child, &arma_path(ctx.profile()));
        let socket = match accept(&listener, &mut child, CONNECT_TIMEOUT, ctx.profile())? {
            Accepted::Connected(socket) => socket,
            Accepted::Exited => return Ok((report, Outcome::Disconnected)),
            Accepted::TimedOut => {
                // a stuck Arma would otherwise be left open
                child.kill();
                return Ok((report, Outcome::NotConnected));
            }
        };
        // only one Arma is expected, a late connection from another must not be accepted
        drop(listener);
        info!("Connected to Arma");

        let mut writer = socket.try_clone()?;
        let (events_tx, events_rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || read_loop(socket, &events_tx));

        let outcome = self.event_loop(ctx, &events_rx, &mut writer, &mut child);
        if outcome == Outcome::Finished {
            // Arma may already be closing, a failure here is not a problem
            let _ = send(
                &toarma::Message::Control(toarma::Control::Exit),
                &mut writer,
            );
        }
        Ok((report, outcome))
    }

    fn event_loop(
        &self,
        ctx: &Context,
        events: &Receiver<Event>,
        writer: &mut TcpStream,
        child: &mut ArmaProcess,
    ) -> Outcome {
        let mut last_tick = Instant::now();
        loop {
            match events.recv_timeout(TICK) {
                Ok(Event::Message(mission, message)) => {
                    let Some(action) = self
                        .actions
                        .iter()
                        .find(|a| a.missions(ctx).iter().any(|m| m.1.as_str() == mission))
                    else {
                        warn!("No action for mission `{mission}`: {message:?}");
                        continue;
                    };
                    for message in action.incoming(ctx, message) {
                        if send(&message, writer).is_err() {
                            return Outcome::Disconnected;
                        }
                    }
                }
                Ok(Event::Disconnected) | Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                    info!("Arma has disconnected");
                    return Outcome::Disconnected;
                }
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            }
            if last_tick.elapsed() >= TICK {
                last_tick = Instant::now();
                for action in &self.actions {
                    for message in action.outgoing(ctx) {
                        if send(&message, writer).is_err() {
                            return Outcome::Disconnected;
                        }
                    }
                }
                if self.actions.iter().all(|a| a.finished()) {
                    return Outcome::Finished;
                }
                if child.exited() {
                    info!("Arma has exited");
                    return Outcome::Disconnected;
                }
            }
        }
    }
}

enum Accepted {
    Connected(TcpStream),
    /// Arma exited before connecting
    Exited,
    /// Arma did not connect in time
    TimedOut,
}

/// Wait for Arma to connect
fn accept(
    listener: &TcpListener,
    child: &mut ArmaProcess,
    timeout: Duration,
    profile: &Path,
) -> Result<Accepted, Error> {
    listener.set_nonblocking(true)?;
    info!("Waiting for Arma...");
    let start = Instant::now();
    let mut did_warn = false;
    let mut log = LogProgress::new(profile);
    loop {
        match listener.accept() {
            Ok((socket, _)) => {
                socket.set_nonblocking(false)?;
                let _ = socket.set_nodelay(true);
                return Ok(Accepted::Connected(socket));
            }
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::Interrupted
                ) => {}
            // a client that gave up before it was accepted, keep waiting for Arma
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::ConnectionAborted | std::io::ErrorKind::ConnectionReset
                ) =>
            {
                debug!("Ignoring failed connection: {e}");
            }
            Err(e) => return Err(e.into()),
        }
        if child.exited() {
            error!(
                "Arma exited before connecting to HEMTT, check its RPT log in the hemtt profile"
            );
            return Ok(Accepted::Exited);
        }
        if child.seen()
            && let Some(stalled) = log.stalled(STARTUP_STALL)
        {
            error!(
                "Arma has not written to its log for {} seconds while starting, it appears to be stuck, closing it",
                STARTUP_STALL.as_secs()
            );
            if let Stalled(Some(line)) = stalled {
                error!("The last line of its log: {line}");
            }
            return Ok(Accepted::TimedOut);
        }
        let waited = start.elapsed();
        // On Linux the process list shows if Steam started Arma at all, it ignores a launch
        // while it believes Arma is still running
        if cfg!(target_os = "linux") && !child.seen() && waited >= NOT_STARTED {
            error!(
                "Arma did not start within {} seconds, Steam may still consider a previous Arma to be running, or be waiting for input",
                NOT_STARTED.as_secs()
            );
            return Ok(Accepted::TimedOut);
        }
        if waited >= timeout {
            error!(
                "Arma did not connect within {} seconds, giving up",
                timeout.as_secs()
            );
            return Ok(Accepted::TimedOut);
        }
        if !did_warn && waited >= CONNECT_WARN && timeout > CONNECT_WARN {
            if child.seen() {
                warn!(
                    "Still waiting after {} seconds, giving up after {}",
                    CONNECT_WARN.as_secs(),
                    timeout.as_secs()
                );
            } else {
                warn!(
                    "Arma has not started after {} seconds, Steam may be waiting for input or updating Arma, giving up after {}",
                    CONNECT_WARN.as_secs(),
                    timeout.as_secs()
                );
            }
            did_warn = true;
        }
        std::thread::sleep(TICK);
    }
}

/// Watches Arma's RPT log grow while it starts
struct LogProgress {
    profile: std::path::PathBuf,
    size: u64,
    changed: Instant,
    last_poll: Instant,
}

impl LogProgress {
    fn new(profile: &Path) -> Self {
        Self {
            profile: profile.to_path_buf(),
            size: 0,
            changed: Instant::now(),
            last_poll: Instant::now(),
        }
    }

    /// The newest RPT in the profile, and its size
    fn current(&self) -> Option<(std::path::PathBuf, u64)> {
        fs_err::read_dir(&self.profile)
            .ok()?
            .flatten()
            .filter(|e| {
                e.path()
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("rpt"))
            })
            .filter_map(|e| {
                let meta = e.metadata().ok()?;
                Some((e.path(), meta.len(), meta.modified().ok()?))
            })
            .max_by_key(|(_, _, modified)| *modified)
            .map(|(path, len, _)| (path, len))
    }

    /// `Some` if the log has not grown for `limit`
    fn stalled(&mut self, limit: Duration) -> Option<Stalled> {
        if self.last_poll.elapsed() < Duration::from_secs(1) {
            return None;
        }
        self.last_poll = Instant::now();
        let current = self.current();
        let size = current.as_ref().map_or(0, |(_, size)| *size);
        if size != self.size {
            self.size = size;
            self.changed = Instant::now();
            return None;
        }
        if self.changed.elapsed() < limit {
            return None;
        }
        Some(Stalled(current.and_then(|(path, _)| {
            let text = fs_err::read(path).ok()?;
            String::from_utf8_lossy(&text)
                .lines()
                .rev()
                .find(|l| !l.trim().is_empty())
                .map(|l| l.trim().to_string())
        })))
    }
}

/// The log stopped growing, with its last line if it could be read
#[derive(Debug, PartialEq, Eq)]
struct Stalled(Option<String>);

/// Read messages from Arma until the connection is lost
///
/// Control and log messages are handled here, everything else is passed on
/// with the mission it came from
fn read_loop(mut socket: TcpStream, events: &Sender<Event>) {
    let mut current = None;
    loop {
        let message = match read_message(&mut socket) {
            Ok(Some(message)) => message,
            Ok(None) => continue,
            Err(e) => {
                debug!("Connection to Arma closed: {e}");
                let _ = events.send(Event::Disconnected);
                return;
            }
        };
        trace!("Received: {:?}", message);
        match message {
            fromarma::Message::Control(fromarma::Control::Mission(mission)) => {
                let mission = mission_name(&mission);
                debug!("Mission: {}", mission);
                current = Some(mission);
            }
            fromarma::Message::Log(level, text) => match level {
                fromarma::Level::Trace => trace!("arma: {}", text),
                fromarma::Level::Debug => debug!("arma: {}", text),
                fromarma::Level::Info => info!("arma: {}", text),
                fromarma::Level::Warn => warn!("arma: {}", text),
                fromarma::Level::Error => error!("arma: {}", text),
            },
            message => {
                let Some(current) = &current else {
                    warn!("Message without mission: {:?}", message);
                    continue;
                };
                if events
                    .send(Event::Message(current.clone(), message))
                    .is_err()
                {
                    return;
                }
            }
        }
    }
}

/// The name of a mission, from the path Arma reports
///
/// Internal missions are reported by their folder name in `autotest`,
/// custom missions by their full path
fn mission_name(path: &str) -> String {
    if let Some((_, mission)) = path.split_once("\\autotest\\") {
        mission.replace('\\', "")
    } else {
        path.trim_end_matches('\\').to_string()
    }
}

/// Read a single length prefixed message
///
/// Returns `Ok(None)` if the message could not be parsed, the stream is still usable
fn read_message(socket: &mut TcpStream) -> std::io::Result<Option<fromarma::Message>> {
    match control::read(socket)? {
        Ok(message) => Ok(Some(message)),
        Err((e, buf)) => {
            warn!(
                "Failed to parse message from Arma: {e}: {}",
                String::from_utf8_lossy(&buf[..buf.len().min(1000)])
            );
            Ok(None)
        }
    }
}

fn send(message: &toarma::Message, socket: &mut TcpStream) -> std::io::Result<()> {
    trace!("sending: {:?}", message);
    control::write(socket, message)
}

/// A path as Arma sees it
///
/// Arma runs under Proton on Linux, where the root of the filesystem is `Z:`
#[must_use]
pub fn arma_path(path: &Path) -> String {
    let path = path.display().to_string();
    if cfg!(windows) {
        path
    } else {
        format!("Z:{}", path.replace('/', "\\"))
    }
}

fn launch(
    ctx: &Context,
    launch_args: &LaunchArgs,
    launch_options: &LaunchOptions,
) -> Result<(Report, Option<Child>), Error> {
    let (mut report, launcher) = Launcher::new(ctx.global(), launch_args, launch_options)?;

    let Some(mut launcher) = launcher else {
        return Ok((report, None));
    };
    launcher.add_self_mod()?;

    let profile = arma_path(ctx.profile());
    let args = vec![
        format!("-profiles={profile}"),
        "-name=hemtt".to_string(),
        "-window".to_string(),
        // keep running when the window is not focused, tests and photos would pause otherwise
        "-noPause".to_string(),
        "-noPauseAudio".to_string(),
        format!("-autotest={profile}\\Users\\hemtt\\autotest.cfg"),
        format!("-cfg=\"{profile}\\arma3.cfg\""),
        format!("-mod=\"{profile}\\@hemtt\""),
    ];

    let child = launcher.launch(args, false, &mut report)?;
    Ok((report, child))
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};

    use super::*;

    /// A process that stays running for a few seconds, standing in for Arma
    fn sleeper() -> ArmaProcess {
        let mut command = if cfg!(windows) {
            let mut command = std::process::Command::new("cmd");
            command.args(["/C", "ping -n 5 127.0.0.1 >NUL"]);
            command
        } else {
            let mut command = std::process::Command::new("sleep");
            command.arg("5");
            command
        };
        ArmaProcess::new(command.spawn().expect("spawn"), "unused")
    }

    #[test]
    fn mission_names() {
        assert_eq!(
            mission_name("C:\\Temp\\hemtt\\profile\\autotest\\hemtt_test.VR\\"),
            "hemtt_test.VR"
        );
        assert_eq!(
            mission_name("C:\\Missions\\custom.VR\\"),
            "C:\\Missions\\custom.VR"
        );
    }

    #[test]
    fn log_progress() {
        let dir = std::env::temp_dir().join(format!("hemtt-log-progress-{}", std::process::id()));
        fs_err::create_dir_all(&dir).expect("dir");
        let rpt = dir.join("Arma3_x64.rpt");
        fs_err::write(&rpt, "start\n").expect("write");
        let mut log = LogProgress::new(&dir);
        log.last_poll = Instant::now()
            .checked_sub(Duration::from_secs(2))
            .expect("time");
        assert!(log.stalled(Duration::ZERO).is_none(), "grew from nothing");
        fs_err::write(&rpt, "start\nLoading movesType CfgMovesMaleSdr\n").expect("write");
        log.last_poll = Instant::now()
            .checked_sub(Duration::from_secs(2))
            .expect("time");
        assert!(log.stalled(Duration::ZERO).is_none(), "grew");
        log.last_poll = Instant::now()
            .checked_sub(Duration::from_secs(2))
            .expect("time");
        assert_eq!(
            log.stalled(Duration::ZERO),
            Some(Stalled(Some(String::from(
                "Loading movesType CfgMovesMaleSdr"
            ))))
        );
        log.last_poll = Instant::now()
            .checked_sub(Duration::from_secs(2))
            .expect("time");
        assert!(
            log.stalled(Duration::from_secs(60)).is_none(),
            "not for long enough"
        );
        let _ = fs_err::remove_dir_all(&dir);
    }

    #[test]
    fn accept_times_out() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let mut child = sleeper();
        let start = Instant::now();
        assert!(matches!(
            accept(
                &listener,
                &mut child,
                Duration::from_millis(300),
                Path::new(".")
            )
            .expect("accept"),
            Accepted::TimedOut
        ));
        assert!(start.elapsed() < Duration::from_secs(3));
    }

    #[test]
    fn accepts_a_connection() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr");
        let mut child = sleeper();
        let client = std::thread::spawn(move || TcpStream::connect(addr).expect("connect"));
        assert!(matches!(
            accept(
                &listener,
                &mut child,
                Duration::from_secs(5),
                Path::new(".")
            )
            .expect("accept"),
            Accepted::Connected(_)
        ));
        drop(client.join());
    }

    #[test]
    fn messages_round_trip() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr");
        let mut client = TcpStream::connect(addr).expect("connect");
        let (mut server, _) = listener.accept().expect("accept");

        // HEMTT -> Arma
        send(
            &toarma::Message::Test(toarma::Test::Load("\\x\\a.sqf".to_string())),
            &mut server,
        )
        .expect("send");
        let mut len = [0u8; 4];
        client.read_exact(&mut len).expect("len");
        let mut buf = vec![0u8; u32::from_le_bytes(len) as usize];
        client.read_exact(&mut buf).expect("buf");
        assert!(matches!(
            serde_json::from_slice(&buf).expect("parse"),
            toarma::Message::Test(toarma::Test::Load(f)) if f == "\\x\\a.sqf"
        ));

        // Arma -> HEMTT, written in two parts to check partial reads
        let message =
            serde_json::to_vec(&fromarma::Message::Test(fromarma::Test::Ready)).expect("serialize");
        let len = u32::try_from(message.len()).expect("len");
        client.write_all(&len.to_le_bytes()[..2]).expect("write");
        let writer = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(50));
            client.write_all(&len.to_le_bytes()[2..]).expect("write");
            client.write_all(&message).expect("write");
            client
        });
        assert!(matches!(
            read_message(&mut server).expect("read"),
            Some(fromarma::Message::Test(fromarma::Test::Ready))
        ));
        drop(writer.join().expect("join"));
        assert!(
            read_message(&mut server).is_err(),
            "closed socket is an error"
        );
    }
}
