//! The deck's active worker (specs/core/01-connectivity.md, UI rules 9–12). Sans-IO.

use lattice_key::NodeId;

use crate::pair::PairedWorker;
use crate::workers::WorkerList;

/// The worker the deck links to and shows, by NodeId.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ActiveWorker {
    id: Option<NodeId>,
}

/// What [`ActiveWorker::select`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Selected {
    /// The worker is active now; it was not before.
    Changed,
    /// The worker was already active (rule 10: nothing changes).
    Same,
    /// No paired worker has that NodeId; the active one stays.
    Unknown,
}

impl ActiveWorker {
    /// The active worker on start: the most recently paired one, if any (rule 9).
    pub fn latest(list: &WorkerList) -> Self {
        Self {
            id: list.latest().map(PairedWorker::id),
        }
    }

    /// Makes worker `id` of `list` active (rule 10).
    pub fn select(&mut self, list: &WorkerList, id: NodeId) -> Selected {
        if self.id == Some(id) {
            Selected::Same
        } else if list.workers().iter().any(|w| w.id() == id) {
            self.id = Some(id);
            Selected::Changed
        } else {
            Selected::Unknown
        }
    }

    /// The active worker's NodeId.
    pub fn id(&self) -> Option<NodeId> {
        self.id
    }

    /// The active worker in `list`.
    pub fn worker<'a>(&self, list: &'a WorkerList) -> Option<&'a PairedWorker> {
        let id = self.id?;
        list.workers().iter().find(|w| w.id() == id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lattice_key::{NodeKey, SecretKeyBytes};
    use lattice_sync_proto::Contact;

    fn id(seed: u8) -> NodeId {
        NodeKey::from_secret(SecretKeyBytes::new([seed; 32])).node_id()
    }

    fn list(n: u8) -> WorkerList {
        let mut list = WorkerList::default();
        for seed in 1..=n {
            list.add(PairedWorker {
                contact: Contact::new(id(seed), "192.168.1.5:7441".parse().unwrap()),
                name: format!("worker-{seed}"),
            });
        }
        list
    }

    #[test]
    fn the_active_worker_on_start_is_the_most_recently_paired_one() {
        let list = list(2);
        let active = ActiveWorker::latest(&list);
        assert_eq!(active.id(), Some(id(2)));
        assert_eq!(
            active.worker(&list).map(|w| w.name.as_str()),
            Some("worker-2")
        );
    }

    #[test]
    fn with_no_paired_worker_there_is_no_active_one() {
        let list = WorkerList::default();
        let active = ActiveWorker::latest(&list);
        assert_eq!(active.id(), None);
        assert!(active.worker(&list).is_none());
    }

    #[test]
    fn selecting_a_paired_worker_makes_it_active() {
        let list = list(2);
        let mut active = ActiveWorker::latest(&list);
        assert_eq!(active.select(&list, id(1)), Selected::Changed);
        assert_eq!(
            active.worker(&list).map(|w| w.name.as_str()),
            Some("worker-1")
        );
        assert_eq!(active.select(&list, id(1)), Selected::Same);
        assert_eq!(active.id(), Some(id(1)));
    }

    #[test]
    fn selecting_an_unknown_worker_is_refused() {
        let list = list(2);
        let mut active = ActiveWorker::latest(&list);
        assert_eq!(active.select(&list, id(9)), Selected::Unknown);
        assert_eq!(active.id(), Some(id(2)));
    }
}
