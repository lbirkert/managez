use std::collections::HashMap;
use std::io::{ErrorKind, Read, Write};
use std::path::Path;

use anyhow::{Result, anyhow};
use base64::Engine;
use managez_core::AgentToServer;
use portable_pty::{Child, CommandBuilder, MasterPty, PtySize, native_pty_system};
use tokio::sync::mpsc::UnboundedSender;

pub struct TerminalCommand {
    pub program: String,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
}

struct TerminalSession {
    master: Box<dyn MasterPty + Send>,
    writer: Box<dyn Write + Send>,
    child: Box<dyn Child + Send + Sync>,
}

pub struct TerminalManager {
    sessions: HashMap<i64, TerminalSession>,
    outbound: UnboundedSender<AgentToServer>,
}

impl TerminalManager {
    pub fn new(outbound: UnboundedSender<AgentToServer>) -> Self {
        Self {
            sessions: HashMap::new(),
            outbound,
        }
    }

    pub fn open(
        &mut self,
        session_id: i64,
        cols: u16,
        rows: u16,
        custom: Option<TerminalCommand>,
    ) -> Result<()> {
        if self.sessions.contains_key(&session_id) {
            return Err(anyhow!("terminal session already exists"));
        }

        let size = PtySize {
            rows: rows.clamp(5, 200),
            cols: cols.clamp(10, 500),
            pixel_width: 0,
            pixel_height: 0,
        };
        let pair = native_pty_system()
            .openpty(size)
            .map_err(|err| anyhow!("failed to open pty: {err}"))?;

        let mut command = if let Some(custom) = custom {
            let mut builder = CommandBuilder::new(custom.program);
            for arg in custom.args {
                builder.arg(arg);
            }
            for (key, value) in custom.env {
                builder.env(key, value);
            }
            builder
        } else {
            CommandBuilder::new(resolve_shell())
        };
        command.env("TERM", "xterm-256color");
        command.env("COLORTERM", "truecolor");
        if let Some(home) = std::env::var_os("HOME") {
            command.cwd(home);
        }

        let child = pair
            .slave
            .spawn_command(command)
            .map_err(|err| anyhow!("failed to spawn shell: {err}"))?;
        drop(pair.slave);

        let master = pair.master;
        let writer = master
            .take_writer()
            .map_err(|err| anyhow!("failed to take pty writer: {err}"))?;
        let mut reader = master
            .try_clone_reader()
            .map_err(|err| anyhow!("failed to take pty reader: {err}"))?;

        let outbound = self.outbound.clone();
        std::thread::spawn(move || {
            let mut buffer = [0_u8; 8192];
            loop {
                match reader.read(&mut buffer) {
                    Ok(0) => break,
                    Ok(count) => {
                        let data =
                            base64::engine::general_purpose::STANDARD.encode(&buffer[..count]);
                        if outbound
                            .send(AgentToServer::TerminalOutput { session_id, data })
                            .is_err()
                        {
                            break;
                        }
                    }
                    Err(err) if err.kind() == ErrorKind::Interrupted => continue,
                    Err(_) => break,
                }
            }
            let _ = outbound.send(AgentToServer::TerminalClosed {
                session_id,
                reason: None,
            });
        });

        self.sessions.insert(
            session_id,
            TerminalSession {
                master,
                writer,
                child,
            },
        );
        Ok(())
    }

    pub fn input(&mut self, session_id: i64, data: &str) {
        let Some(session) = self.sessions.get_mut(&session_id) else {
            return;
        };
        if let Err(err) = session
            .writer
            .write_all(data.as_bytes())
            .and_then(|()| session.writer.flush())
        {
            tracing::debug!(%session_id, error = %err, "terminal input write failed");
        }
    }

    pub fn resize(&mut self, session_id: i64, cols: u16, rows: u16) {
        let Some(session) = self.sessions.get(&session_id) else {
            return;
        };
        let size = PtySize {
            rows: rows.clamp(5, 200),
            cols: cols.clamp(10, 500),
            pixel_width: 0,
            pixel_height: 0,
        };
        if let Err(err) = session.master.resize(size) {
            tracing::debug!(%session_id, error = %err, "terminal resize failed");
        }
    }

    pub fn close(&mut self, session_id: &i64) {
        if let Some(session) = self.sessions.remove(session_id) {
            let TerminalSession {
                master,
                writer,
                mut child,
            } = session;
            let _ = child.kill();
            drop(writer);
            drop(master);
            // Reap the child off the async connection task; the kill above and
            // dropping the PTY make it exit promptly.
            std::thread::spawn(move || {
                let _ = child.wait();
            });
        }
    }
}

impl Drop for TerminalManager {
    fn drop(&mut self) {
        let sessions: Vec<i64> = self.sessions.keys().copied().collect();
        for session_id in sessions {
            self.close(&session_id);
        }
    }
}

fn resolve_shell() -> String {
    if cfg!(target_os = "windows") {
        if let Ok(comspec) = std::env::var("COMSPEC") {
            let comspec = comspec.trim();
            if !comspec.is_empty() {
                return comspec.to_owned();
            }
        }
        return "powershell.exe".to_owned();
    }
    if let Ok(shell) = std::env::var("SHELL") {
        let shell = shell.trim();
        if !shell.is_empty() && Path::new(shell).exists() {
            return shell.to_owned();
        }
    }
    for candidate in ["/bin/bash", "/bin/sh"] {
        if Path::new(candidate).exists() {
            return candidate.to_owned();
        }
    }
    "/bin/sh".to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[tokio::test]
    async fn pty_roundtrips_shell_output() {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let mut manager = TerminalManager::new(tx);
        let session_id = managez_core::next_id();
        manager.open(session_id, 80, 24, None).expect("open pty");
        manager.input(session_id, "printf 'managez-terminal-ok\\n'\n");

        let mut output = String::new();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        while tokio::time::Instant::now() < deadline {
            match tokio::time::timeout(Duration::from_millis(500), rx.recv()).await {
                Ok(Some(AgentToServer::TerminalOutput {
                    session_id: id,
                    data,
                })) if id == session_id => {
                    let decoded = base64::engine::general_purpose::STANDARD
                        .decode(&data)
                        .expect("base64 output");
                    output.push_str(&String::from_utf8_lossy(&decoded));
                    if output.contains("managez-terminal-ok") {
                        break;
                    }
                }
                Ok(Some(AgentToServer::TerminalClosed { .. })) => break,
                Ok(Some(_)) => {}
                Ok(None) => break,
                Err(_) => {}
            }
        }
        manager.close(&session_id);
        assert!(
            output.contains("managez-terminal-ok"),
            "output was: {output:?}"
        );
    }
}
