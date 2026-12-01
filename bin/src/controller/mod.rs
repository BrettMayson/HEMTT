//! Control Arma from HEMTT
//!
//! HEMTT launches Arma with the `@hemtt` mod and an autotest config listing the missions
//! the actions need. The `hemtt_comm` extension connects back over TCP, and messages are
//! exchanged as length prefixed JSON, see [`hemtt_common::arma::control`].

use std::{
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    path::Path,
    process::Child,
    sync::mpsc::{Receiver, Sender},
    time::{Duration, Instant},
};

use hemtt_common::{
    arma::control::{fromarma, toarma},
    config::LaunchOptions,
};

use crate::{
    commands::launch::{LaunchArgs, launcher::Launcher},
    context::Context,
    error::Error,
    report::Report,
};

mod action;
mod profile;

/// TCP port for communication between HEMTT and Arma 3
/// Using port 21337 (HEMTT backwards in leet speak)
const HEMTT_TCP_PORT: u16 = 21337;

/// How often actions are polled for outgoing messages
const TICK: Duration = Duration::from_millis(100);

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
        let listener = TcpListener::bind(format!("127.0.0.1:{HEMTT_TCP_PORT}"))?;
        let (report, child) = launch(ctx, launch_args, launch_options)?;
        let Some(mut child) = child else {
            return Ok((report, Outcome::NotLaunched));
        };
        let Some(socket) = accept(&listener, &mut child)? else {
            return Ok((report, Outcome::Disconnected));
        };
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
        child: &mut Child,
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
                if arma_exited(child) {
                    info!("Arma has exited");
                    return Outcome::Disconnected;
                }
            }
        }
    }
}

/// Wait for Arma to connect
///
/// Returns `None` if Arma exits before connecting
fn accept(listener: &TcpListener, child: &mut Child) -> Result<Option<TcpStream>, Error> {
    listener.set_nonblocking(true)?;
    info!("Waiting for Arma...");
    let start = Instant::now();
    let mut did_warn = false;
    loop {
        match listener.accept() {
            Ok((socket, _)) => {
                socket.set_nonblocking(false)?;
                let _ = socket.set_nodelay(true);
                return Ok(Some(socket));
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
            Err(e) => return Err(e.into()),
        }
        if arma_exited(child) {
            error!("Arma exited before connecting to HEMTT");
            return Ok(None);
        }
        if !did_warn && start.elapsed().as_secs() > 120 {
            warn!("Still waiting after 120 seconds");
            did_warn = true;
        }
        std::thread::sleep(TICK);
    }
}

/// Whether the launched Arma process has exited
///
/// Only Windows launches Arma directly, on other platforms the child is Steam
fn arma_exited(child: &mut Child) -> bool {
    if !cfg!(windows) {
        return false;
    }
    match child.try_wait() {
        Ok(Some(_)) => true,
        Ok(None) => false,
        Err(e) => {
            warn!("No longer able to determine Arma's status: {e}");
            true
        }
    }
}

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
    let mut len_buf = [0u8; 4];
    socket.read_exact(&mut len_buf)?;
    let len = u32::from_le_bytes(len_buf) as usize;
    let mut buf = vec![0u8; len];
    socket.read_exact(&mut buf)?;
    match serde_json::from_slice(&buf) {
        Ok(message) => Ok(Some(message)),
        Err(e) => {
            warn!(
                "Failed to parse message from Arma: {e}: {}",
                String::from_utf8_lossy(&buf)
            );
            Ok(None)
        }
    }
}

fn send(message: &toarma::Message, socket: &mut TcpStream) -> std::io::Result<()> {
    let message = serde_json::to_string(message).map_err(std::io::Error::other)?;
    trace!("sending: {}", message);
    let len = u32::try_from(message.len()).map_err(std::io::Error::other)?;
    socket.write_all(&len.to_le_bytes())?;
    socket.write_all(message.as_bytes())?;
    socket.flush()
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
        format!("-autotest={profile}\\Users\\hemtt\\autotest.cfg"),
        format!("-cfg=\"{profile}\\arma3.cfg\""),
        format!("-mod=\"{profile}\\@hemtt\""),
    ];

    let child = launcher.launch(args, false, &mut report)?;
    Ok((report, child))
}

#[cfg(test)]
mod tests {
    use super::*;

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
