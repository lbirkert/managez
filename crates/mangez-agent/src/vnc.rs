use std::collections::HashMap;

use anyhow::{Result, anyhow};
use base64::Engine;
use mangez_core::AgentToServer;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::mpsc::{self, UnboundedSender};
use uuid::Uuid;

enum VncCommand {
    Data(Vec<u8>),
    Close,
}

/// Tunnels raw RFB traffic between the server and a local TCP VNC endpoint.
pub struct VncManager {
    default_target: String,
    sessions: HashMap<Uuid, UnboundedSender<VncCommand>>,
    outbound: UnboundedSender<AgentToServer>,
}

impl VncManager {
    pub fn new(outbound: UnboundedSender<AgentToServer>, default_target: String) -> Self {
        Self {
            default_target,
            sessions: HashMap::new(),
            outbound,
        }
    }

    pub async fn open(&mut self, session_id: Uuid) -> Result<()> {
        if self.sessions.contains_key(&session_id) {
            return Err(anyhow!("VNC session already exists"));
        }

        let stream = TcpStream::connect(&self.default_target)
            .await
            .map_err(|err| {
                anyhow!(
                    "failed to connect to VNC server {}: {err}",
                    self.default_target
                )
            })?;
        let _ = stream.set_nodelay(true);
        let (mut reader, mut writer) = stream.into_split();
        let (command_tx, mut command_rx) = mpsc::unbounded_channel::<VncCommand>();
        let outbound = self.outbound.clone();

        tokio::spawn(async move {
            let mut buffer = [0_u8; 16 * 1024];
            let reason = loop {
                tokio::select! {
                    command = command_rx.recv() => {
                        match command {
                            Some(VncCommand::Data(data)) => {
                                if let Err(err) = writer.write_all(&data).await {
                                    break Some(format!("VNC write failed: {err}"));
                                }
                            }
                            Some(VncCommand::Close) | None => break None,
                        }
                    }
                    result = reader.read(&mut buffer) => {
                        match result {
                            Ok(0) => break Some("VNC server closed the connection".to_owned()),
                            Ok(count) => {
                                let data = base64::engine::general_purpose::STANDARD
                                    .encode(&buffer[..count]);
                                if outbound
                                    .send(AgentToServer::VncOutput { session_id, data })
                                    .is_err()
                                {
                                    break None;
                                }
                            }
                            Err(err) => break Some(format!("VNC read failed: {err}")),
                        }
                    }
                }
            };
            let _ = outbound.send(AgentToServer::VncClosed { session_id, reason });
        });

        self.sessions.insert(session_id, command_tx);
        Ok(())
    }

    pub fn input(&mut self, session_id: Uuid, data: &str) {
        let Some(sender) = self.sessions.get(&session_id) else {
            return;
        };
        match base64::engine::general_purpose::STANDARD.decode(data) {
            Ok(bytes) => {
                let _ = sender.send(VncCommand::Data(bytes));
            }
            Err(err) => {
                tracing::debug!(%session_id, error = %err, "invalid base64 VNC input");
            }
        }
    }

    pub fn close(&mut self, session_id: &Uuid) {
        if let Some(sender) = self.sessions.remove(session_id) {
            let _ = sender.send(VncCommand::Close);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[tokio::test]
    async fn tunnels_rfb_bytes_both_ways() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind mock vnc");
        let target = listener.local_addr().expect("local addr").to_string();

        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.expect("accept vnc");
            stream
                .write_all(b"RFB 003.008\n")
                .await
                .expect("write banner");
            let mut request = [0_u8; 18];
            stream.read_exact(&mut request).await.expect("read request");
            stream.shutdown().await.expect("shutdown vnc");
            request
        });

        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut manager = VncManager::new(tx, target);
        let session_id = Uuid::new_v4();
        manager.open(session_id).await.expect("open vnc");

        let banner = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                match rx.recv().await {
                    Some(AgentToServer::VncOutput {
                        session_id: id,
                        data,
                    }) if id == session_id => {
                        let bytes = base64::engine::general_purpose::STANDARD
                            .decode(&data)
                            .expect("base64 banner");
                        if bytes == b"RFB 003.008\n" {
                            break bytes;
                        }
                    }
                    Some(AgentToServer::VncClosed { .. }) => panic!("VNC closed too early"),
                    Some(_) => {}
                    None => panic!("agent channel closed"),
                }
            }
        })
        .await
        .expect("banner timeout");

        assert_eq!(banner, b"RFB 003.008\n");
        manager.input(
            session_id,
            &base64::engine::general_purpose::STANDARD.encode(b"hello-from-browser"),
        );

        let received = tokio::time::timeout(Duration::from_secs(5), server)
            .await
            .expect("server timeout")
            .expect("server task");
        assert_eq!(&received[..], b"hello-from-browser");

        let closed = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                match rx.recv().await {
                    Some(AgentToServer::VncClosed { session_id: id, .. }) if id == session_id => {
                        break true;
                    }
                    Some(_) => {}
                    None => break false,
                }
            }
        })
        .await
        .expect("close timeout");
        assert!(closed);
    }
}
