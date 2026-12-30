use std::collections::HashMap;
use std::sync::Arc;

use mangez_core::ServerToAgent;
use tokio::sync::{Mutex, mpsc};
use uuid::Uuid;

/// Tracks currently connected agents so API routes can report live status and
/// later send console/action requests over the same outbound connection.
#[derive(Clone, Default)]
pub struct AgentHub {
    inner: Arc<Mutex<HashMap<Uuid, ActiveConnection>>>,
}

struct ActiveConnection {
    connection_id: Uuid,
    tx: mpsc::Sender<ServerToAgent>,
}

impl AgentHub {
    pub async fn register(&self, agent_id: Uuid, tx: mpsc::Sender<ServerToAgent>) -> Uuid {
        let connection_id = Uuid::new_v4();
        self.inner
            .lock()
            .await
            .insert(agent_id, ActiveConnection { connection_id, tx });
        connection_id
    }

    /// Remove a connection only if it is still the active one for this agent.
    pub async fn unregister(&self, agent_id: &Uuid, connection_id: Uuid) -> bool {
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

    pub async fn disconnect(&self, agent_id: &Uuid) {
        if let Some(connection) = self.inner.lock().await.remove(agent_id) {
            let _ = connection
                .tx
                .send(ServerToAgent::Error {
                    message: "agent was removed".to_owned(),
                })
                .await;
        }
    }

    pub async fn is_online(&self, agent_id: &Uuid) -> bool {
        self.inner.lock().await.contains_key(agent_id)
    }

    pub async fn send(&self, agent_id: &Uuid, message: &ServerToAgent) -> bool {
        let tx = self.inner.lock().await.get(agent_id).map(|c| c.tx.clone());
        match tx {
            Some(tx) => tx.send(message.clone()).await.is_ok(),
            None => false,
        }
    }
}
