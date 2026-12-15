use crate::error::state_reply;
use lattice_proc_ipc::{CloseMode, JournalId, Offset, ProcRef, Reply, Request};

impl crate::server::Server {
    /// Dispatches one decoded request and returns its immediate reply, if any.
    /// Subscription setup and delayed `Wait` replies are queued separately.
    pub(crate) fn dispatch(&mut self, client: usize, request: Request) -> Option<Reply> {
        match request {
            Request::Hello { .. } => Some(Reply::Hello {
                version: lattice_proc_ipc::PROTOCOL_VERSION,
                features: 0,
            }),
            Request::Open {
                journal,
                meta,
                budget,
            } => self.open(journal, meta, budget),
            Request::Spawn(spec) => Some(self.spawn_process(spec)),
            Request::List => Some(self.list()),
            Request::Subscribe { journal, from_off } => self.subscribe(client, journal, from_off),
            Request::Unsubscribe { journal } => {
                self.unsubscribe(client, journal);
                None
            }
            Request::Trim { journal, upto } => self.trim(journal, upto),
            Request::Input {
                journal,
                proc,
                epoch,
                bytes,
            } => {
                let proc_ref = ProcRef::new(proc, epoch);
                self.input(client, journal, proc_ref, bytes)
            }
            Request::Resize {
                journal,
                proc,
                epoch,
                size,
            } => {
                let proc_ref = ProcRef::new(proc, epoch);
                self.resize(journal, proc_ref, size)
            }
            Request::Signal {
                journal,
                proc,
                epoch,
                signo,
            } => {
                let proc_ref = ProcRef::new(proc, epoch);
                self.signal(journal, proc_ref, signo)
            }
            Request::Drop { journal } => self.drop_journal(journal),
            Request::Close { journal, mode } => self.close(journal, mode),
            Request::Wait { journal } => self.wait_journal(client, journal),
        }
    }

    fn open(&mut self, journal: JournalId, meta: Vec<u8>, budget: u64) -> Option<Reply> {
        match self.core.open(journal, meta, budget) {
            Ok(info) => {
                self.sessions.entry(info.journal()).or_default();
                Some(Reply::Opened {
                    journal: info.journal(),
                    start_off: info.start_off(),
                    end_off: info.end_off(),
                    start_seq: info.start_seq(),
                    next_seq: info.next_seq(),
                })
            }
            Err(error) => Some(state_reply(error)),
        }
    }

    fn list(&mut self) -> Reply {
        match self.core.list() {
            Ok(list) => Reply::Journals(list),
            Err(error) => state_reply(error),
        }
    }

    fn subscribe(&mut self, client: usize, journal: JournalId, from_off: Offset) -> Option<Reply> {
        let info = match self.core.journal_info(&journal) {
            Ok(info) => info,
            Err(error) => return Some(state_reply(error)),
        };
        let clamp = Offset::new(from_off.raw().min(info.end_off().raw()));
        let cursor = if clamp.raw() < info.start_off().raw() {
            let gap = Reply::Gap {
                journal,
                new_start: info.start_off(),
            };
            if !self.queue_reply(client, gap) {
                return None;
            }
            info.start_off()
        } else {
            clamp
        };
        self.subscriptions
            .entry(journal)
            .or_default()
            .insert(client, cursor);
        None
    }

    fn unsubscribe(&mut self, client: usize, journal: JournalId) {
        let empty = match self.subscriptions.get_mut(&journal) {
            Some(subs) => {
                subs.remove(&client);
                subs.is_empty()
            }
            None => false,
        };
        if empty {
            self.subscriptions.remove(&journal);
        }
    }

    fn trim(&mut self, journal: JournalId, upto: Offset) -> Option<Reply> {
        match self.core.trim(&journal, upto) {
            Ok(start_off) => Some(Reply::Trimmed { journal, start_off }),
            Err(error) => Some(state_reply(error)),
        }
    }

    fn drop_journal(&mut self, journal: JournalId) -> Option<Reply> {
        match self.core.drop_journal(&journal) {
            Ok(()) => {
                self.sessions.remove(&journal);
                self.descendants.remove(&journal);
                self.closing.remove(&journal);
                self.subscriptions.remove(&journal);
                self.pending_waits.retain(|(_, waited)| *waited != journal);
                Some(Reply::Dropped { journal })
            }
            Err(error) => Some(state_reply(error)),
        }
    }

    fn close(&mut self, journal: JournalId, mode: CloseMode) -> Option<Reply> {
        match self.core.close(&journal, mode) {
            Ok(effective) => {
                self.closing.insert(journal, effective);
                self.signal_journal(journal, effective);
                Some(Reply::Closed { journal })
            }
            Err(error) => Some(state_reply(error)),
        }
    }

    fn wait_journal(&mut self, client: usize, journal: JournalId) -> Option<Reply> {
        match self.core.wait_ready(&journal) {
            Ok(true) => Some(Reply::Waited { journal }),
            Ok(false) => {
                self.pending_waits.push((client, journal));
                None
            }
            Err(error) => Some(state_reply(error)),
        }
    }
}
