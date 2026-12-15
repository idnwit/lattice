use crate::limits::PROC_MAX_CLIENT_BUF_BYTES;
use lattice_proc_ipc::{JournalId, Offset, Reply};
use lattice_proc_state::RetainedRecord;

/// What one pumped subscriber produced.
#[derive(Debug, Clone, Copy, Default)]
struct Pumped {
    emitted: bool,
    blocked: bool,
}

impl crate::server::Server {
    /// Moves journal entries into subscriber buffers until each client pauses
    /// at `PROC_MAX_CLIENT_BUF_BYTES` or catches up (LP-22, LP-27). Returns
    /// `(emitted, blocked)`.
    pub(crate) fn pump(&mut self) -> (bool, bool) {
        let mut emitted = false;
        let mut blocked = false;
        let journals: Vec<JournalId> = self.subscriptions.keys().copied().collect();
        for journal in journals {
            let clients: Vec<(usize, Offset)> = match self.subscriptions.get(&journal) {
                Some(subs) => subs
                    .iter()
                    .map(|(client, cursor)| (*client, *cursor))
                    .collect(),
                None => continue,
            };
            for (client, cursor) in clients {
                let pumped = self.pump_client(journal, client, cursor);
                emitted |= pumped.emitted;
                blocked |= pumped.blocked;
            }
        }
        (emitted, blocked)
    }

    /// Pumps one subscriber from its cursor; advances the stored cursor after
    /// each gap or emitted entry.
    fn pump_client(&mut self, journal: JournalId, client: usize, cursor: Offset) -> Pumped {
        if !self.client_has_fanout_room(client) {
            return Pumped {
                emitted: false,
                blocked: true,
            };
        }
        let plan = match self.core.read_from(&journal, cursor) {
            Ok(plan) => plan,
            Err(error) => {
                tracing::debug!(code = error.code(), "journal read failed");
                return Pumped::default();
            }
        };
        let mut pumped = Pumped::default();
        if let Some(new_start) = plan.gap() {
            if !self.queue_reply(client, Reply::Gap { journal, new_start }) {
                return pumped;
            }
            pumped.emitted = true;
            self.set_cursor(journal, client, new_start);
        }
        for record in plan.records() {
            if !self.client_has_fanout_room(client) {
                pumped.blocked = true;
                break;
            }
            let reply = entry_reply(journal, record);
            if !self.queue_reply(client, reply) {
                return pumped;
            }
            pumped.emitted = true;
            self.set_cursor(journal, client, record_end(record));
        }
        pumped
    }

    fn client_has_fanout_room(&self, client: usize) -> bool {
        match self.clients.get(client) {
            Some(Some(client)) => {
                client.out.len() < PROC_MAX_CLIENT_BUF_BYTES && !client.close_after_flush
            }
            _ => false,
        }
    }

    fn set_cursor(&mut self, journal: JournalId, client: usize, cursor: Offset) {
        if let Some(subs) = self.subscriptions.get_mut(&journal)
            && let Some(entry) = subs.get_mut(&client)
        {
            *entry = cursor;
        }
    }

    /// Answers pending `Wait` requests whose journal is now drained (LP-45).
    pub(crate) fn flush_ready_waits(&mut self) {
        if self.pending_waits.is_empty() {
            return;
        }
        let waits = std::mem::take(&mut self.pending_waits);
        for (client, journal) in waits {
            match self.core.wait_ready(&journal) {
                Ok(true) => {
                    self.queue_reply(client, Reply::Waited { journal });
                }
                Ok(false) => self.pending_waits.push((client, journal)),
                Err(error) => {
                    self.queue_reply(client, crate::error::state_reply(error));
                }
            }
        }
    }
}

/// Builds one stream `Entry` reply from a retained record.
fn entry_reply(journal: JournalId, record: &RetainedRecord) -> Reply {
    let proc_ref = record.proc_ref();
    Reply::Entry {
        journal,
        offset: record.offset(),
        seq: record.seq(),
        proc: proc_ref.proc(),
        epoch: proc_ref.epoch(),
        kind: record.kind().clone(),
    }
}

/// Exclusive byte offset just past one retained record.
fn record_end(record: &RetainedRecord) -> Offset {
    let len = u64::try_from(record.encoded().len()).unwrap_or(u64::MAX);
    Offset::new(
        record
            .offset()
            .raw()
            .checked_add(len)
            .unwrap_or(record.offset().raw()),
    )
}
