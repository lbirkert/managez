use std::path::Path;
use std::process::{Command, Stdio};

use managez_core::AgentAction;

#[cfg(target_os = "windows")]
fn program_for(action: AgentAction) -> Command {
    let mut command = Command::new("shutdown");
    match action {
        AgentAction::Shutdown => command.args(["/s", "/t", "0"]),
        AgentAction::Reboot => command.args(["/r", "/t", "0"]),
    };
    command
}

#[cfg(not(target_os = "windows"))]
fn program_for(action: AgentAction) -> Command {
    if cfg!(target_os = "linux") && Path::new("/run/systemd/system").exists() {
        let mut command = Command::new("systemctl");
        match action {
            AgentAction::Shutdown => command.arg("poweroff"),
            AgentAction::Reboot => command.arg("reboot"),
        };
        return command;
    }

    let shutdown = Path::new("/sbin/shutdown");
    let mut command = if shutdown.exists() {
        Command::new(shutdown)
    } else {
        Command::new("shutdown")
    };
    match action {
        AgentAction::Shutdown => command.arg("-h").arg("now"),
        AgentAction::Reboot => command.arg("-r").arg("now"),
    };
    command
}

/// Start a host shutdown or reboot in the background.
///
/// The agent process may be terminated by the operating system as part of the
/// action, so this only reports whether the command was spawned successfully.
pub fn request(action: AgentAction) -> Result<(), String> {
    let mut command = program_for(action);
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let mut child = command
        .spawn()
        .map_err(|err| format!("failed to start {}: {err}", action.as_str()))?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}
