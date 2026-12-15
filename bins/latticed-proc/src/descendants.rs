use lattice_proc_ipc::CloseMode;
use lattice_proc_ipc::JournalId;
use std::collections::{BTreeMap, BTreeSet};

impl crate::server::Server {
    /// Reconciles adopted session descendants against `/proc`: members of a
    /// recorded session that are not recorded process pids are adopted, and
    /// vanished adopted pids are cleared (LP-37, LP-44 to LP-46).
    pub(crate) fn reconcile_descendants(&mut self) {
        let Some((session_owner, recorded_pids)) = self.session_inputs() else {
            return;
        };
        let sessions: Vec<u32> = session_owner.keys().copied().collect();
        let members = match lattice_proc_sys::processes_in_sessions(&sessions) {
            Ok(members) => members,
            Err(error) => {
                tracing::debug!(error = %error, "session scan failed");
                return;
            }
        };
        let mut current = current_descendants(&session_owner, &recorded_pids, members);
        let journals: Vec<JournalId> = self.sessions.keys().copied().collect();
        for journal in journals {
            let new_set = current.remove(&journal).unwrap_or_default();
            self.reconcile_journal(journal, new_set);
        }
    }

    fn session_inputs(&self) -> Option<(BTreeMap<u32, JournalId>, BTreeSet<u32>)> {
        let mut session_owner: BTreeMap<u32, JournalId> = BTreeMap::new();
        let mut recorded_pids: BTreeSet<u32> = BTreeSet::new();
        for (journal, sessions) in &self.sessions {
            for session in sessions {
                session_owner.insert(*session, *journal);
                recorded_pids.insert(*session);
            }
        }
        (!session_owner.is_empty()).then_some((session_owner, recorded_pids))
    }

    fn reconcile_journal(&mut self, journal: JournalId, new_set: BTreeSet<u32>) {
        let old_set = self.descendants.remove(&journal).unwrap_or_default();
        for pid in new_set.difference(&old_set).copied().collect::<Vec<_>>() {
            if let Err(error) = self.core.adopt_descendant(&journal, pid) {
                tracing::warn!(code = error.code(), "adopt descendant failed");
            }
        }
        for pid in old_set.difference(&new_set).copied().collect::<Vec<_>>() {
            if let Err(error) = self.core.reap_descendant(&journal, pid) {
                tracing::warn!(code = error.code(), "reap descendant failed");
            }
        }
        if !new_set.is_empty() {
            self.descendants.insert(journal, new_set);
        }
    }

    /// Repeats closing signals for every still-closing journal after a reap
    /// (LP-44).
    pub(crate) fn resignal_closing(&mut self) {
        let closing: Vec<(JournalId, CloseMode)> = self
            .closing
            .iter()
            .map(|(journal, mode)| (*journal, *mode))
            .collect();
        for (journal, mode) in closing {
            self.signal_journal(journal, mode);
        }
    }

    /// Sends the close signal to each live recorded process group and every
    /// `/proc` member of the journal's recorded sessions (LP-44).
    pub(crate) fn signal_journal(&mut self, journal: JournalId, mode: CloseMode) {
        let signo = match mode {
            CloseMode::Close => 1,
            CloseMode::Kill => 9,
        };
        let pgids: Vec<u32> = self
            .children
            .iter()
            .filter(|(key, _)| key.journal == journal)
            .map(|(_, live)| live.pid)
            .collect();
        for pgid in pgids {
            if let Err(error) = lattice_proc_sys::signal_process_group(pgid, signo) {
                tracing::debug!(error = %error, "process group signal failed");
            }
        }
        let sessions: Vec<u32> = self
            .sessions
            .get(&journal)
            .map(|set| set.iter().copied().collect())
            .unwrap_or_default();
        if sessions.is_empty() {
            return;
        }
        match lattice_proc_sys::processes_in_sessions(&sessions) {
            Ok(members) => {
                for member in members {
                    if let Err(error) = lattice_proc_sys::signal_process(member.pid(), signo) {
                        tracing::debug!(error = %error, "session signal failed");
                    }
                }
            }
            Err(error) => tracing::debug!(error = %error, "close session scan failed"),
        }
    }
}

fn current_descendants(
    owners: &BTreeMap<u32, JournalId>,
    recorded_pids: &BTreeSet<u32>,
    members: Vec<lattice_proc_sys::SessionProcess>,
) -> BTreeMap<JournalId, BTreeSet<u32>> {
    let mut current: BTreeMap<JournalId, BTreeSet<u32>> = BTreeMap::new();
    for member in members {
        let pid = member.pid();
        if recorded_pids.contains(&pid) {
            continue;
        }
        if let Some(journal) = owners.get(&member.session()) {
            current.entry(*journal).or_default().insert(pid);
        }
    }
    current
}
