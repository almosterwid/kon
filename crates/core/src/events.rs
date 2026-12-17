use tokio::sync::broadcast;
use uuid::Uuid;

use crate::models::{BackgroundJobStatus, VerificationStatus};

#[derive(Debug, Clone)]
pub enum DomainEvent {
    KnowledgeCreated {
        user_id: Uuid,
        item_id: Uuid,
        title: String,
    },
    KnowledgeUpdated {
        user_id: Uuid,
        item_id: Uuid,
    },
    KnowledgeDeleted {
        user_id: Uuid,
        item_id: Uuid,
    },
    GraphUpdated {
        user_id: Uuid,
        nodes_added: usize,
        edges_added: usize,
    },
    VerificationCompleted {
        user_id: Uuid,
        item_id: Uuid,
        status: VerificationStatus,
    },
    JobUpdated(BackgroundJobStatus),
}

#[derive(Clone)]
pub struct EventBus {
    sender: broadcast::Sender<DomainEvent>,
}

impl EventBus {
    pub fn new(capacity: usize) -> Self {
        let (sender, _) = broadcast::channel(capacity);
        Self { sender }
    }

    pub fn publish(&self, event: DomainEvent) {
        let _ = self.sender.send(event);
    }

    pub fn subscribe(&self) -> broadcast::Receiver<DomainEvent> {
        self.sender.subscribe()
    }
}

impl Default for EventBus {
    fn default() -> Self {
        Self::new(256)
    }
}
