use std::collections::HashMap;
use std::sync::Arc;

use managez_core::{DockerContainerConfig, DockerImage, FileEntry, ServerToAgent, next_id};
use tokio::sync::{Mutex, mpsc, oneshot};

/// Tracks currently connected agents so API routes can report live status and
/// send console/action requests over the same outbound connection.
#[derive(Clone, Default)]
pub struct AgentHub {
    inner: Arc<Mutex<HashMap<i64, ActiveConnection>>>,
}

struct ActiveConnection {
    connection_id: i64,
    tx: mpsc::Sender<ServerToAgent>,
}

impl AgentHub {
    pub async fn register(&self, agent_id: i64, tx: mpsc::Sender<ServerToAgent>) -> i64 {
        let connection_id = next_id();
        self.inner
            .lock()
            .await
            .insert(agent_id, ActiveConnection { connection_id, tx });
        connection_id
    }

    /// Remove a connection only if it is still the active one for this agent.
    pub async fn unregister(&self, agent_id: &i64, connection_id: i64) -> bool {
        let mut inner = self.inner.lock().await;
        if inner
            .get(agent_id)
            .is_some_and(|c| c.connection_id == connection_id)
        {
            inner.remove(agent_id);
            true
        } else {
            false
        }
    }

    pub async fn disconnect(&self, agent_id: &i64) {
        if let Some(connection) = self.inner.lock().await.remove(agent_id) {
            let _ = connection
                .tx
                .send(ServerToAgent::Error {
                    message: "agent was removed".to_owned(),
                })
                .await;
        }
    }

    pub async fn is_online(&self, agent_id: &i64) -> bool {
        self.inner.lock().await.contains_key(agent_id)
    }

    pub async fn connection_id(&self, agent_id: &i64) -> Option<i64> {
        self.inner
            .lock()
            .await
            .get(agent_id)
            .map(|c| c.connection_id)
    }

    #[allow(dead_code)]
    pub async fn send(&self, agent_id: &i64, message: &ServerToAgent) -> bool {
        let tx = self.inner.lock().await.get(agent_id).map(|c| c.tx.clone());
        match tx {
            Some(tx) => tx.send(message.clone()).await.is_ok(),
            None => false,
        }
    }

    /// Send a message only if the agent is still on the expected connection.
    pub async fn send_on_connection(
        &self,
        agent_id: &i64,
        connection_id: i64,
        message: &ServerToAgent,
    ) -> bool {
        let tx = {
            let inner = self.inner.lock().await;
            inner
                .get(agent_id)
                .filter(|c| c.connection_id == connection_id)
                .map(|c| c.tx.clone())
        };
        match tx {
            Some(tx) => tx.send(message.clone()).await.is_ok(),
            None => false,
        }
    }
}

/// Response delivered by an agent to a pending Docker API request.
#[derive(Debug, Clone)]
pub enum DockerResponse {
    Images {
        success: bool,
        message: String,
        images: Vec<DockerImage>,
    },
    Operation {
        success: bool,
        message: String,
        resource_id: Option<String>,
    },
    Logs {
        success: bool,
        message: String,
        logs: String,
    },
    Inspect {
        success: bool,
        message: String,
        config: Option<DockerContainerConfig>,
    },
    Failed(String),
}

struct PendingDocker {
    agent_id: i64,
    connection_id: i64,
    tx: oneshot::Sender<DockerResponse>,
}

/// Correlates request/response Docker operations sent over agent connections.
#[derive(Clone, Default)]
pub struct DockerHub {
    pending: Arc<Mutex<HashMap<i64, PendingDocker>>>,
}

impl DockerHub {
    pub async fn register(
        &self,
        request_id: i64,
        agent_id: i64,
        connection_id: i64,
    ) -> oneshot::Receiver<DockerResponse> {
        let (tx, rx) = oneshot::channel();
        self.pending.lock().await.insert(
            request_id,
            PendingDocker {
                agent_id,
                connection_id,
                tx,
            },
        );
        rx
    }

    pub async fn resolve(&self, request_id: i64, response: DockerResponse) {
        if let Some(pending) = self.pending.lock().await.remove(&request_id) {
            let _ = pending.tx.send(response);
        }
    }

    pub async fn cancel(&self, request_id: i64) {
        self.pending.lock().await.remove(&request_id);
    }

    pub async fn fail_connection(&self, agent_id: i64, connection_id: i64, message: &str) {
        let pending: Vec<PendingDocker> = {
            let mut inner = self.pending.lock().await;
            let ids: Vec<i64> = inner
                .iter()
                .filter(|(_, pending)| {
                    pending.agent_id == agent_id && pending.connection_id == connection_id
                })
                .map(|(id, _)| *id)
                .collect();
            ids.into_iter().filter_map(|id| inner.remove(&id)).collect()
        };
        for pending in pending {
            let _ = pending.tx.send(DockerResponse::Failed(message.to_owned()));
        }
    }
}

/// Response delivered by an agent to a pending file manager request.
#[derive(Debug, Clone)]
pub enum FileResponse {
    Entries {
        success: bool,
        message: String,
        entries: Vec<FileEntry>,
    },
    Content {
        success: bool,
        message: String,
        content: String,
    },
    Failed(String),
}

struct PendingFile {
    agent_id: i64,
    connection_id: i64,
    tx: oneshot::Sender<FileResponse>,
}

/// Correlates request/response file manager calls sent over agent connections.
#[derive(Clone, Default)]
pub struct FileHub {
    pending: Arc<Mutex<HashMap<i64, PendingFile>>>,
}

impl FileHub {
    pub async fn register(
        &self,
        request_id: i64,
        agent_id: i64,
        connection_id: i64,
    ) -> oneshot::Receiver<FileResponse> {
        let (tx, rx) = oneshot::channel();
        self.pending.lock().await.insert(
            request_id,
            PendingFile {
                agent_id,
                connection_id,
                tx,
            },
        );
        rx
    }

    pub async fn resolve(&self, request_id: i64, response: FileResponse) {
        if let Some(pending) = self.pending.lock().await.remove(&request_id) {
            let _ = pending.tx.send(response);
        }
    }

    pub async fn cancel(&self, request_id: i64) {
        self.pending.lock().await.remove(&request_id);
    }

    pub async fn fail_connection(&self, agent_id: i64, connection_id: i64, message: &str) {
        let pending: Vec<PendingFile> = {
            let mut inner = self.pending.lock().await;
            let ids: Vec<i64> = inner
                .iter()
                .filter(|(_, pending)| {
                    pending.agent_id == agent_id && pending.connection_id == connection_id
                })
                .map(|(id, _)| *id)
                .collect();
            ids.into_iter().filter_map(|id| inner.remove(&id)).collect()
        };
        for pending in pending {
            let _ = pending.tx.send(FileResponse::Failed(message.to_owned()));
        }
    }
}

/// Event delivered from an agent to the browser WebSocket driving a terminal.
#[derive(Debug, Clone)]
pub enum TerminalEvent {
    Output(String),
    Closed(Option<String>),
}

struct ActiveTerminal {
    agent_id: i64,
    connection_id: i64,
    tx: mpsc::Sender<TerminalEvent>,
}

/// Routes terminal protocol messages between agent connections and browser
/// terminal WebSockets.
#[derive(Clone, Default)]
pub struct TerminalHub {
    inner: Arc<Mutex<HashMap<i64, ActiveTerminal>>>,
}

impl TerminalHub {
    pub async fn register(
        &self,
        session_id: i64,
        agent_id: i64,
        connection_id: i64,
        tx: mpsc::Sender<TerminalEvent>,
    ) {
        self.inner.lock().await.insert(
            session_id,
            ActiveTerminal {
                agent_id,
                connection_id,
                tx,
            },
        );
    }

    pub async fn unregister(&self, session_id: i64) {
        self.inner.lock().await.remove(&session_id);
    }

    pub async fn publish(&self, session_id: i64, event: TerminalEvent) -> bool {
        let tx = self
            .inner
            .lock()
            .await
            .get(&session_id)
            .map(|terminal| terminal.tx.clone());
        match tx {
            Some(tx) => tx.send(event).await.is_ok(),
            None => false,
        }
    }

    /// Notify and forget all terminal sessions belonging to an agent
    /// connection, e.g. because the agent disconnected or reconnected.
    pub async fn close_connection_sessions(&self, agent_id: i64, connection_id: i64, reason: &str) {
        let senders: Vec<mpsc::Sender<TerminalEvent>> = {
            let mut inner = self.inner.lock().await;
            let ids: Vec<i64> = inner
                .iter()
                .filter(|(_, terminal)| {
                    terminal.agent_id == agent_id && terminal.connection_id == connection_id
                })
                .map(|(id, _)| *id)
                .collect();
            ids.into_iter()
                .filter_map(|id| inner.remove(&id).map(|terminal| terminal.tx))
                .collect()
        };
        for tx in senders {
            let _ = tx
                .send(TerminalEvent::Closed(Some(reason.to_owned())))
                .await;
        }
    }
}

/// Event delivered from an agent to the browser WebSocket driving VNC.
#[derive(Debug, Clone)]
pub enum VncEvent {
    Data(String),
    Closed(Option<String>),
}

struct ActiveVnc {
    agent_id: i64,
    connection_id: i64,
    tx: mpsc::Sender<VncEvent>,
}

/// Routes VNC protocol messages between agent connections and browser VNC
/// WebSockets.
#[derive(Clone, Default)]
pub struct VncHub {
    inner: Arc<Mutex<HashMap<i64, ActiveVnc>>>,
}

impl VncHub {
    pub async fn register(
        &self,
        session_id: i64,
        agent_id: i64,
        connection_id: i64,
        tx: mpsc::Sender<VncEvent>,
    ) {
        self.inner.lock().await.insert(
            session_id,
            ActiveVnc {
                agent_id,
                connection_id,
                tx,
            },
        );
    }

    pub async fn unregister(&self, session_id: i64) {
        self.inner.lock().await.remove(&session_id);
    }

    pub async fn publish(&self, session_id: i64, event: VncEvent) -> bool {
        let tx = self
            .inner
            .lock()
            .await
            .get(&session_id)
            .map(|vnc| vnc.tx.clone());
        match tx {
            Some(tx) => tx.send(event).await.is_ok(),
            None => false,
        }
    }

    pub async fn close_connection_sessions(&self, agent_id: i64, connection_id: i64, reason: &str) {
        let senders: Vec<mpsc::Sender<VncEvent>> = {
            let mut inner = self.inner.lock().await;
            let ids: Vec<i64> = inner
                .iter()
                .filter(|(_, vnc)| vnc.agent_id == agent_id && vnc.connection_id == connection_id)
                .map(|(id, _)| *id)
                .collect();
            ids.into_iter()
                .filter_map(|id| inner.remove(&id).map(|vnc| vnc.tx))
                .collect()
        };
        for tx in senders {
            let _ = tx.send(VncEvent::Closed(Some(reason.to_owned()))).await;
        }
    }
}
