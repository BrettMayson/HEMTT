use std::{
    path::{Path, PathBuf},
    process::Command,
};

use hemtt_common::STEAM_APP_ID;

use crate::Error;

#[allow(clippy::unnecessary_wraps)] // To match the linux function signature
pub fn windows(arma3: &Path, executable: &str, args: &[String]) -> Result<Command, Error> {
    let mut path = arma3.to_path_buf();
    let exe = PathBuf::from(executable);
    if exe.is_absolute() {
        path = exe;
    } else {
        path.push(exe);
    }
    path.set_extension("exe");
    info!(
        "Launching {:?} with:\n  {}",
        arma3.display(),
        args.join("\n  ")
    );
    let mut cmd = std::process::Command::new(path);
    cmd.args(args);
    Ok(cmd)
}

pub fn linux(args: &[String], dry_run: bool) -> Result<Command, Error> {
    // check if flatpak steam is installed
    let flatpak = std::process::Command::new("flatpak")
        .arg("list")
        .arg("--app")
        .output()
        .is_ok_and(|o| String::from_utf8_lossy(&o.stdout).contains("com.valvesoftware.Steam"));
    let cmd = if flatpak {
        info!("Using flatpak steam with:\n  {}", args.join("\n  "));
        if !dry_run {
            warn!(
                "A flatpak override will be created to grant Steam access to the .hemttout directory"
            );
            std::process::Command::new("flatpak")
                .arg("override")
                .arg("--user")
                .arg("com.valvesoftware.Steam")
                .arg(format!("--filesystem={}", {
                    let mut path = std::env::current_dir()?;
                    path.push(".hemttout/dev");
                    path.display().to_string()
                }))
                .spawn()?
                .wait()?;
        }
        let mut cmd = std::process::Command::new("flatpak");
        cmd.arg("run")
            .arg("com.valvesoftware.Steam")
            .arg("-applaunch")
            .arg(STEAM_APP_ID)
            .arg("-nolauncher")
            .args(args)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        cmd
    } else if std::path::Path::new("/bin/distrobox-host-exec").exists()
        || std::path::Path::new("/usr/bin/distrobox-host-exec").exists()
    {
        info!(
            "Using distrobox-host-exec steam with:\n  {}",
            args.join("\n  ")
        );
        let mut cmd = std::process::Command::new("distrobox-host-exec");
        cmd.arg("steam")
            .arg("-applaunch")
            .arg(STEAM_APP_ID)
            .arg("-nolauncher")
            .args(args)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        cmd
    } else {
        info!("Using native steam with:\n  {}", args.join("\n  "));
        let mut cmd = std::process::Command::new("steam");
        cmd.arg("-applaunch")
            .arg(STEAM_APP_ID)
            .arg("-nolauncher")
            .args(args)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        cmd
    };
    Ok(cmd)
}

#[allow(clippy::unnecessary_wraps)]
pub fn macos(args: &[String]) -> Result<Command, Error> {
    info!("Launching with:\n  {}", args.join("\n  "));
    let mut cmd = std::process::Command::new("/Applications/Steam.app/Contents/MacOS/steam_osx");
    cmd.arg("-applaunch")
        .arg(STEAM_APP_ID)
        .arg("-nolauncher")
        .args(args)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    Ok(cmd)
}
