use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Result, anyhow};
use base64::Engine;
use managez_core::AgentToServer;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::Mutex;
use tokio::sync::mpsc::{self, UnboundedSender};

use crate::rfb_proxy::{self, BrowserIo};
use crate::virtualization::VirtualizationManager;
use crate::vnc_provision::{VncEndpoint, VncProvisioner};

pub(crate) enum VncCommand {
    Data(Vec<u8>),
    Close,
}

/// Tunnels raw RFB traffic between the server and a local TCP VNC endpoint.
pub struct VncManager {
    default_target: String,
    sessions: HashMap<i64, UnboundedSender<VncCommand>>,
    outbound: UnboundedSender<AgentToServer>,
    auto_provision: bool,
    vnc_password: Option<String>,
    provisioner: Arc<Mutex<VncProvisioner>>,
    virtualization: VirtualizationManager,
}

impl VncManager {
    pub fn new(
        outbound: UnboundedSender<AgentToServer>,
        default_target: String,
        auto_provision: bool,
        vnc_password: Option<String>,
        virtualization: VirtualizationManager,
    ) -> Self {
        Self {
            default_target,
            sessions: HashMap::new(),
            outbound,
            auto_provision,
            vnc_password,
            provisioner: Arc::new(Mutex::new(VncProvisioner::new())),
            virtualization,
        }
    }

    pub fn open(&mut self, session_id: i64, resource_id: Option<String>) -> Result<()> {
        if self.sessions.contains_key(&session_id) {
            return Err(anyhow!("VNC session already exists"));
        }

        let (command_tx, mut command_rx) = mpsc::unbounded_channel::<VncCommand>();
        self.sessions.insert(session_id, command_tx);

        let target = self.default_target.clone();
        let outbound = self.outbound.clone();
        let auto_provision = self.auto_provision;
        let vnc_password = self.vnc_password.clone();
        let provisioner = self.provisioner.clone();
        let virtualization = self.virtualization.clone();

        tokio::spawn(async move {
            let connected = match resource_id.as_deref() {
                Some(resource_id) => {
                    open_proxmox_vnc(
                        &virtualization,
                        resource_id,
                        session_id,
                        &mut command_rx,
                        &outbound,
                    )
                    .await
                }
                None => {
                    connect_stream(
                        &target,
                        auto_provision,
                        vnc_password.as_deref(),
                        provisioner,
                    )
                    .await
                }
            };
            let stream = match connected {
                Ok(stream) => stream,
                Err(reason) => {
                    let _ = outbound.send(AgentToServer::VncClosed {
                        session_id,
                        reason: Some(bounded_reason(&reason)),
                    });
                    return;
                }
            };
            let _ = stream.set_nodelay(true);
            let (mut reader, mut writer) = stream.into_split();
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
            let _ = outbound.send(AgentToServer::VncClosed {
                session_id,
                reason: reason.map(|reason| bounded_reason(&reason)),
            });
        });

        Ok(())
    }

    pub fn input(&mut self, session_id: i64, data: &str) {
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

    pub fn close(&mut self, session_id: &i64) {
        if let Some(sender) = self.sessions.remove(session_id) {
            let _ = sender.send(VncCommand::Close);
        }
    }
}

/// WebSocket close frames allow 123 bytes of reason; keep headroom so the
/// server never has to truncate (and lose the actionable tail).
fn bounded_reason(reason: &str) -> String {
    const MAX: usize = 116;
    if reason.len() <= MAX {
        return reason.to_owned();
    }
    let mut end = MAX - 3;
    while !reason.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}...", &reason[..end])
}

async fn open_proxmox_vnc(
    virtualization: &VirtualizationManager,
    resource_id: &str,
    session_id: i64,
    command_rx: &mut mpsc::UnboundedReceiver<VncCommand>,
    outbound: &UnboundedSender<AgentToServer>,
) -> Result<TcpStream, String> {
    let endpoint = virtualization.vnc_endpoint(resource_id).await?;
    let stream = tokio::time::timeout(
        Duration::from_secs(5),
        TcpStream::connect(&endpoint.address),
    )
    .await
    .map_err(|_| format!("VNC proxy {}: timed out", endpoint.address))?
    .map_err(|err| format!("VNC proxy {}: {}", endpoint.address, connect_error(&err)))?;
    let mut browser = BrowserIo::new(command_rx, outbound, session_id);
    rfb_proxy::proxy_handshake(stream, endpoint.password.as_deref(), &mut browser).await
}

fn connect_error(err: &std::io::Error) -> String {
    match err.kind() {
        std::io::ErrorKind::ConnectionRefused => "connection refused".to_owned(),
        std::io::ErrorKind::TimedOut => "connection timed out".to_owned(),
        _ => err.to_string(),
    }
}

async fn connect_stream(
    target: &str,
    auto_provision: bool,
    password: Option<&str>,
    provisioner: Arc<Mutex<VncProvisioner>>,
) -> Result<TcpStream, String> {
    {
        let mut guard = provisioner.lock().await;
        if let Err(err) = guard.prepare(target, auto_provision).await {
            tracing::debug!(error = %err, "could not prepare VNC server before connecting");
        }
    }
    let first_error =
        match tokio::time::timeout(Duration::from_secs(2), TcpStream::connect(target)).await {
            Ok(Ok(stream)) => return Ok(stream),
            Ok(Err(err)) => connect_error(&err),
            Err(_) => "connection timed out".to_owned(),
        };

    let unreachable = format!("VNC {target}: {first_error}");
    if !auto_provision {
        return Err(unreachable);
    }
    let Some(endpoint) = VncEndpoint::parse(target) else {
        return Err(unreachable);
    };
    if !endpoint.is_loopback() {
        return Err(unreachable);
    }

    {
        let mut guard = provisioner.lock().await;
        if let Err(err) = guard.ensure(target, password).await {
            return Err(format!("{unreachable}; auto-setup: {err}"));
        }
    }

    match tokio::time::timeout(Duration::from_secs(3), TcpStream::connect(target)).await {
        Ok(Ok(stream)) => Ok(stream),
        Ok(Err(err)) => Err(format!(
            "{}; auto-setup left no listener",
            format!("VNC {target}: {}", connect_error(&err))
        )),
        Err(_) => Err(format!("VNC {target}: timed out after auto-setup")),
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
        let mut manager = VncManager::new(tx, target, false, None, VirtualizationManager::new());
        let session_id = managez_core::next_id();
        manager.open(session_id, None).expect("open vnc");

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
