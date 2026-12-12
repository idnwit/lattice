use std::collections::VecDeque;

use lattice_sync_wire::SyncMessage;

use crate::{REPLICA_QUEUE_BYTES, REPLICA_QUEUE_LEN};

#[derive(Default)]
pub(crate) struct Pending {
    pub(crate) reset: bool,
    pub(crate) catchup: VecDeque<SyncMessage>,
    live: VecDeque<SyncMessage>,
    live_bytes: usize,
}

impl Pending {
    pub(crate) fn clear_queues(&mut self) {
        self.catchup.clear();
        self.live.clear();
        self.live_bytes = 0;
    }

    pub(crate) fn push_live(&mut self, message: SyncMessage, ops_len: usize) -> bool {
        if self.live.len() >= REPLICA_QUEUE_LEN
            || self.live_bytes.saturating_add(ops_len) > REPLICA_QUEUE_BYTES
        {
            return false;
        }
        self.live_bytes = self.live_bytes.saturating_add(ops_len);
        self.live.push_back(message);
        true
    }

    pub(crate) fn pop_live(&mut self) -> Option<SyncMessage> {
        let message = self.live.pop_front()?;
        self.live_bytes = self.live_bytes.saturating_sub(ops_payload_len(&message));
        Some(message)
    }
}

fn ops_payload_len(message: &SyncMessage) -> usize {
    match message {
        SyncMessage::Delta { ops, .. } => ops.len(),
        _ => 0,
    }
}
