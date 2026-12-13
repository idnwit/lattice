//! The latest connection of each deck, for the worker's `pkg.get`.

use std::collections::BTreeMap;

/// The latest connection of each deck. Each insert gets a generation, so
/// the end of a replaced connection never prunes its successor.
pub(crate) struct Decks<K, C> {
    conns: BTreeMap<K, (u64, C)>,
    next: u64,
}

impl<K: Ord, C> Decks<K, C> {
    pub(crate) const fn new() -> Self {
        Self {
            conns: BTreeMap::new(),
            next: 0,
        }
    }

    /// Makes `conn` the latest of `peer`; returns its generation.
    pub(crate) fn insert(&mut self, peer: K, conn: C) -> u64 {
        let generation = self.next;
        self.next = self.next.wrapping_add(1);
        self.conns.insert(peer, (generation, conn));
        generation
    }

    /// The connection `generation` of `peer` ended: it leaves if it is
    /// still the latest.
    pub(crate) fn ended(&mut self, peer: &K, generation: u64) {
        if self
            .conns
            .get(peer)
            .is_some_and(|(latest, _)| *latest == generation)
        {
            self.conns.remove(peer);
        }
    }

    /// The latest connection of `peer`.
    pub(crate) fn get(&self, peer: &K) -> Option<&C> {
        self.conns.get(peer).map(|(_, conn)| conn)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_ended_connection_leaves_only_if_still_latest() {
        let mut decks = Decks::new();
        let first = decks.insert(1_u8, "old");
        let second = decks.insert(1_u8, "new");
        decks.ended(&1, first);
        assert_eq!(decks.get(&1), Some(&"new"), "case=stale end kept latest");
        decks.ended(&1, second);
        assert_eq!(decks.get(&1), None, "case=latest end pruned");
    }
}
