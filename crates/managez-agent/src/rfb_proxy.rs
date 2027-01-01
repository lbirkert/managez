//! RFB authentication proxy for Proxmox VNC proxies.
//!
//! Proxmox serves VM consoles through a localhost-only VNC proxy that expects
//! VNC authentication with a password returned by the `vncproxy` API. The
//! browser's noVNC client connects to us without credentials, so we terminate
//! that handshake locally and authenticate to the Proxmox proxy on its behalf.

use std::time::Duration;

use base64::Engine;
use des::Des;
use des::cipher::generic_array::GenericArray;
use des::cipher::{BlockEncrypt, KeyInit};
use managez_core::AgentToServer;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::time::timeout;

use crate::vnc::VncCommand;

const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(15);
const RFB_38: &[u8; 12] = b"RFB 003.008\n";
const RFB_33: &[u8; 12] = b"RFB 003.003\n";

/// Browser-side transport during the synthetic RFB handshake.
pub(crate) struct BrowserIo<'a> {
    commands: &'a mut UnboundedReceiver<VncCommand>,
    outbound: &'a tokio::sync::mpsc::UnboundedSender<AgentToServer>,
    session_id: i64,
    pending: Vec<u8>,
}

impl<'a> BrowserIo<'a> {
    pub(crate) fn new(
        commands: &'a mut UnboundedReceiver<VncCommand>,
        outbound: &'a tokio::sync::mpsc::UnboundedSender<AgentToServer>,
        session_id: i64,
    ) -> Self {
        Self {
            commands,
            outbound,
            session_id,
            pending: Vec::new(),
        }
    }

    async fn send(&self, bytes: &[u8]) -> Result<(), String> {
        let data = base64::engine::general_purpose::STANDARD.encode(bytes);
        self.outbound
            .send(AgentToServer::VncOutput {
                session_id: self.session_id,
                data,
            })
            .map_err(|_| "browser connection closed".to_owned())
    }

    async fn read_exact(&mut self, len: usize) -> Result<Vec<u8>, String> {
        let deadline = tokio::time::Instant::now() + HANDSHAKE_TIMEOUT;
        while self.pending.len() < len {
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            if remaining.is_zero() {
                return Err("VNC handshake timed out".to_owned());
            }
            match timeout(remaining, self.commands.recv()).await {
                Ok(Some(VncCommand::Data(data))) => self.pending.extend_from_slice(&data),
                Ok(Some(VncCommand::Close)) | Ok(None) => {
                    return Err("browser closed the VNC connection".to_owned());
                }
                Err(_) => return Err("VNC handshake timed out".to_owned()),
            }
        }
        let rest = self.pending.split_off(len);
        Ok(std::mem::replace(&mut self.pending, rest))
    }

    fn take_pending(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.pending)
    }
}

fn parse_version(banner: &[u8]) -> Option<(u16, u16)> {
    let text = std::str::from_utf8(banner).ok()?.trim();
    let rest = text.strip_prefix("RFB ")?;
    let (major, minor) = rest.split_once('.')?;
    Some((major.parse().ok()?, minor.parse().ok()?))
}

fn version_bytes(protocol: (u16, u16)) -> &'static [u8; 12] {
    if protocol >= (3, 8) { RFB_38 } else { RFB_33 }
}

fn vnc_auth_response(password: &str, challenge: &[u8]) -> Result<Vec<u8>, String> {
    let mut key = [0_u8; 8];
    let password = password.as_bytes();
    let length = password.len().min(8);
    for (slot, byte) in key.iter_mut().zip(password.iter().take(length)) {
        // VNC authentication uses the DES key with the bits of every password
        // byte reversed, unlike the standard DES key representation.
        *slot = byte.reverse_bits();
    }
    let cipher = Des::new_from_slice(&key).map_err(|_| "invalid VNC password".to_owned())?;
    let mut response = Vec::with_capacity(challenge.len());
    for chunk in challenge.chunks_exact(8) {
        let mut block = GenericArray::clone_from_slice(chunk);
        cipher.encrypt_block(&mut block);
        response.extend_from_slice(&block);
    }
    Ok(response)
}

async fn read_upstream(stream: &mut TcpStream, len: usize, step: &str) -> Result<Vec<u8>, String> {
    let mut buffer = vec![0_u8; len];
    timeout(HANDSHAKE_TIMEOUT, stream.read_exact(&mut buffer))
        .await
        .map_err(|_| format!("Proxmox VNC proxy timed out during {step}"))?
        .map_err(|err| format!("Proxmox VNC proxy read failed during {step}: {err}"))?;
    Ok(buffer)
}

async fn write_upstream(stream: &mut TcpStream, bytes: &[u8], step: &str) -> Result<(), String> {
    timeout(HANDSHAKE_TIMEOUT, stream.write_all(bytes))
        .await
        .map_err(|_| format!("Proxmox VNC proxy timed out during {step}"))?
        .map_err(|err| format!("Proxmox VNC proxy write failed during {step}: {err}"))
}

async fn read_reason(stream: &mut TcpStream) -> String {
    let Ok(length) = read_upstream(stream, 4, "failure reason").await else {
        return String::new();
    };
    let length = u32::from_be_bytes([length[0], length[1], length[2], length[3]]) as usize;
    if length == 0 || length > 4096 {
        return String::new();
    }
    read_upstream(stream, length, "failure reason")
        .await
        .map(|bytes| String::from_utf8_lossy(&bytes).trim().to_owned())
        .unwrap_or_default()
}

async fn check_security_result(stream: &mut TcpStream) -> Result<(), String> {
    let result = read_upstream(stream, 4, "security result").await?;
    if u32::from_be_bytes([result[0], result[1], result[2], result[3]]) == 0 {
        return Ok(());
    }
    let reason = read_reason(stream).await;
    if reason.is_empty() {
        Err("Proxmox VNC proxy rejected authentication".to_owned())
    } else {
        Err(format!(
            "Proxmox VNC proxy rejected authentication: {reason}"
        ))
    }
}

/// Authenticate to the Proxmox VNC proxy, then perform a no-authentication RFB
/// handshake with the browser. Returns the upstream stream ready for raw relay.
pub(crate) async fn proxy_handshake(
    mut upstream: TcpStream,
    password: Option<&str>,
    browser: &mut BrowserIo<'_>,
) -> Result<TcpStream, String> {
    let _ = upstream.set_nodelay(true);

    let banner = read_upstream(&mut upstream, 12, "banner").await?;
    let server_version = parse_version(&banner)
        .ok_or_else(|| "invalid RFB banner from Proxmox VNC proxy".to_owned())?;
    let protocol = if server_version >= (3, 8) {
        (3, 8)
    } else if server_version >= (3, 7) {
        (3, 7)
    } else {
        (3, 3)
    };
    write_upstream(&mut upstream, version_bytes(protocol), "version").await?;

    let security_type = if protocol >= (3, 7) {
        let count = read_upstream(&mut upstream, 1, "security types").await?[0] as usize;
        if count == 0 {
            let reason = read_reason(&mut upstream).await;
            return Err(if reason.is_empty() {
                "Proxmox VNC proxy offered no security types".to_owned()
            } else {
                format!("Proxmox VNC proxy refused connection: {reason}")
            });
        }
        let types = read_upstream(&mut upstream, count, "security types").await?;
        let chosen = if types.contains(&2) {
            2_u8
        } else if types.contains(&1) {
            1_u8
        } else {
            return Err(format!(
                "Proxmox VNC proxy offered unsupported security types: {types:?}"
            ));
        };
        write_upstream(&mut upstream, &[chosen], "security type").await?;
        chosen
    } else {
        let bytes = read_upstream(&mut upstream, 4, "security type").await?;
        let code = u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
        match code {
            0 => {
                let reason = read_reason(&mut upstream).await;
                return Err(if reason.is_empty() {
                    "Proxmox VNC proxy refused connection".to_owned()
                } else {
                    format!("Proxmox VNC proxy refused connection: {reason}")
                });
            }
            1 => 1,
            2 => 2,
            other => {
                return Err(format!(
                    "Proxmox VNC proxy offered unsupported security type {other}"
                ));
            }
        }
    };

    match security_type {
        1 => {
            if protocol >= (3, 8) {
                check_security_result(&mut upstream).await?;
            }
        }
        2 => {
            let challenge = read_upstream(&mut upstream, 16, "VNC challenge").await?;
            let password = password.ok_or_else(|| {
                "Proxmox VNC proxy requested a password but none was returned".to_owned()
            })?;
            let response = vnc_auth_response(password, &challenge)?;
            write_upstream(&mut upstream, &response, "VNC challenge response").await?;
            check_security_result(&mut upstream).await?;
        }
        _ => unreachable!(),
    }

    // Shared flag: allow other viewers to stay connected.
    write_upstream(&mut upstream, &[1], "client init").await?;
    let mut server_init = read_upstream(&mut upstream, 24, "server init").await?;
    let name_length = u32::from_be_bytes([
        server_init[20],
        server_init[21],
        server_init[22],
        server_init[23],
    ]) as usize;
    if name_length > 4096 {
        return Err("Proxmox VNC proxy sent an invalid desktop name".to_owned());
    }
    if name_length > 0 {
        let name = read_upstream(&mut upstream, name_length, "desktop name").await?;
        server_init.extend_from_slice(&name);
    }

    // Present a simple None-authenticated RFB 3.8 connection to the browser.
    browser.send(RFB_38).await?;
    let browser_banner = browser.read_exact(12).await?;
    if parse_version(&browser_banner).is_none() {
        return Err("browser sent an invalid RFB banner".to_owned());
    }
    browser.send(&[1, 1]).await?;
    let chosen = browser.read_exact(1).await?;
    if chosen[0] != 1 {
        return Err("browser selected an unsupported VNC security type".to_owned());
    }
    browser.send(&[0, 0, 0, 0]).await?;
    let _client_init = browser.read_exact(1).await?;
    browser.send(&server_init).await?;

    let pending = browser.take_pending();
    if !pending.is_empty() {
        write_upstream(&mut upstream, &pending, "initial browser data").await?;
    }
    Ok(upstream)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_rfb_banners() {
        assert_eq!(parse_version(b"RFB 003.008\n"), Some((3, 8)));
        assert_eq!(parse_version(b"RFB 003.003\n"), Some((3, 3)));
        assert_eq!(parse_version(b"nope"), None);
    }

    #[test]
    fn des_auth_matches_known_vector() {
        // Standard DES ECB test vector: key 133457799BBCDFF1, plaintext
        // 0123456789ABCDEF -> ciphertext 85E813540F0AB405.
        let challenge = [0x01, 0x23, 0x45, 0x67, 0x89, 0xAB, 0xCD, 0xEF];
        let key = [0x13, 0x34, 0x57, 0x79, 0x9B, 0xBC, 0xDF, 0xF1];
        let cipher = Des::new_from_slice(&key).expect("des key");
        let mut block = GenericArray::clone_from_slice(&challenge);
        cipher.encrypt_block(&mut block);
        assert_eq!(
            block.as_slice(),
            &[0x85, 0xE8, 0x13, 0x54, 0x0F, 0x0A, 0xB4, 0x05]
        );
    }

    #[test]
    fn vnc_auth_reverses_password_key_bits() {
        // Matches noVNC's RFB.genDES("secret", challenge).
        let challenge = [0x01, 0x23, 0x45, 0x67, 0x89, 0xAB, 0xCD, 0xEF];
        let response = vnc_auth_response("secret", &challenge).expect("vnc auth response");
        assert_eq!(
            response.as_slice(),
            &[0x2D, 0x2A, 0x0D, 0xD3, 0x83, 0x42, 0x6C, 0x2E]
        );
    }
}
