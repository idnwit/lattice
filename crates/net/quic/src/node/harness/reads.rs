//! Pushed reads in the harness: one queue per receive half stands for its channel, and
//! room in a full one wakes the node as the owner loop's wait for a permit does
//! (12-node.md, rule 17).

use super::{Harness, Input};
use crate::msg::{ConnKey, NewStream, READ_CHUNKS, ReadItem, Signal};
use quinn_proto::StreamId;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::time::Duration;

type Key = (ConnKey, StreamId);

/// The read channels of one side.
#[derive(Default)]
pub(in crate::node) struct Reads {
    /// Pushed reads not taken yet.
    queues: BTreeMap<Key, VecDeque<ReadItem>>,
    /// Receive halves whose credit ran out.
    full: BTreeSet<Key>,
}

impl Reads {
    /// One pushed read; past the channel's capacity it fails the test.
    pub(super) fn push(&mut self, key: Key, item: ReadItem) {
        let queue = self.queues.entry(key).or_default();
        assert!(queue.len() < READ_CHUNKS, "a read pushed past the channel");
        queue.push_back(item);
    }

    /// The credit of `key` ran out.
    pub(super) fn set_full(&mut self, key: Key) {
        self.full.insert(key);
    }

    fn len(&self, key: Key) -> usize {
        self.queues.get(&key).map_or(0, VecDeque::len)
    }

    /// The `ReadRoom` input of a full receive half whose channel has room again.
    pub(super) fn room(&mut self, key: Key) -> Option<Input> {
        let queued = self.len(key);
        if queued == READ_CHUNKS || !self.full.remove(&key) {
            return None;
        }
        let (conn, stream) = key;
        let room = READ_CHUNKS - queued;
        Some(Input::Signal(Signal::ReadRoom { conn, stream, room }))
    }
}

impl Harness {
    /// Takes the next pushed read of `s` on side `i`.
    pub(in crate::node) fn take_read(&mut self, i: usize, s: NewStream) -> Option<ReadItem> {
        let key = (s.conn, s.id);
        let reads = &mut self.peers[i].reads;
        let item = reads.queues.get_mut(&key)?.pop_front()?;
        if let Some(room) = reads.room(key) {
            self.input(i, room);
        }
        Some(item)
    }

    /// Pushed reads of `s` on side `i` not taken yet.
    pub(in crate::node) fn queued(&self, i: usize, s: NewStream) -> usize {
        self.peers[i].reads.len((s.conn, s.id))
    }

    /// Runs until side `i` has a pushed read of `s`, at most `limit`; takes it.
    pub(in crate::node) fn wait_read(
        &mut self,
        i: usize,
        s: NewStream,
        limit: Duration,
    ) -> Option<ReadItem> {
        let end = self.now + limit;
        while self.queued(i, s) == 0 && self.now < end && self.step_to(end) {}
        self.take_read(i, s)
    }
}
