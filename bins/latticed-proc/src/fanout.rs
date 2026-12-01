//! Subscriber cursors per journal. A slow subscriber never blocks the PTY reader.
//!
//! The journal is the only per-subscriber backlog: a client whose output buffer
//! is full simply stops advancing. If the journal drops entries past its cursor,
//! its next read is `Gap{new_start}` and it continues from there.

use lattice_proc_state::{ProcState, Read, Storage};

/// Index of a connected client in the server's table.
pub(crate) type ClientIdx = usize;

/// Who reads a journal and from where: an offset, and the stream position of the entry
/// there once a read gave it (so the next read needs no search).
#[derive(Debug, Default)]
pub(crate) struct Fanout {
    cursors: Vec<(ClientIdx, u64, Option<u64>)>,
}

impl Fanout {
    /// Starts streaming to `client` from `from_off`. Replaces an existing cursor.
    pub(crate) fn subscribe(&mut self, client: ClientIdx, from_off: u64) {
        self.unsubscribe(client);
        self.cursors.push((client, from_off, None));
    }

    /// Stops streaming to `client`.
    pub(crate) fn unsubscribe(&mut self, client: ClientIdx) {
        self.cursors.retain(|(c, ..)| *c != client);
    }

    /// Hands each subscriber what comes next while `emit(client, read)` accepts it.
    ///
    /// `emit` returns `false` when that client has no room; its cursor stays and
    /// the other subscribers continue. Nothing here waits on a client.
    pub(crate) fn pump<S: Storage>(
        &mut self,
        journal: &ProcState<S>,
        mut emit: impl FnMut(ClientIdx, &Read) -> bool,
    ) {
        for (client, cursor, hint) in &mut self.cursors {
            loop {
                let read = journal.read_at(*cursor, *hint);
                let next = match read {
                    Read::Entry { next, next_pos, .. } => (next, Some(next_pos)),
                    Read::Gap { new_start } => (new_start, None),
                    Read::Empty => break,
                };
                if !emit(*client, &read) {
                    break;
                }
                (*cursor, *hint) = next;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lattice_proc_state::{Entry, Heap};

    fn out(bytes: &[u8]) -> Entry {
        Entry::Out {
            proc: 1,
            bytes: bytes.to_vec(),
        }
    }

    fn journal() -> ProcState<Heap> {
        // The smallest region: a 16 KiB fixed part and two 64 KiB chunks.
        ProcState::create(b"i", b"", (16 << 10) + (128 << 10)).unwrap()
    }

    /// Collects what `pump` hands out; client 2 accepts at most `room2` items.
    fn pump(f: &mut Fanout, j: &ProcState<Heap>, room2: usize) -> Vec<(ClientIdx, String)> {
        let mut got = Vec::new();
        f.pump(j, |c, r| {
            if c == 2 && got.iter().filter(|(c, _)| *c == 2).count() >= room2 {
                return false;
            }
            let s = match r {
                Read::Entry { off, .. } => format!("entry@{off}"),
                Read::Gap { new_start } => format!("gap@{new_start}"),
                Read::Empty => unreachable!(),
            };
            got.push((c, s));
            true
        });
        got
    }

    #[test]
    fn slow_subscriber_never_blocks_the_others() {
        // Two 64 KiB chunks; the third 50 kB entry drops the first chunk.
        let mut j = journal();
        let mut f = Fanout::default();
        f.subscribe(1, 0);
        f.subscribe(2, 0);
        j.append(&out(&[1; 50_000]));
        j.append(&out(&[2; 50_000]));
        let got = pump(&mut f, &j, 0);
        assert_eq!(got, vec![(1, "entry@0".into()), (1, "entry@50000".into())]);
        j.append(&out(&[3; 50_000]));
        let got = pump(&mut f, &j, 2);
        let want = [(1, "entry@100000"), (2, "gap@100000"), (2, "entry@100000")];
        assert_eq!(got, want.map(|(c, s)| (c, s.to_string())).to_vec());
    }

    #[test]
    fn resubscribe_replaces_the_cursor_and_unsubscribe_stops() {
        let mut j = journal();
        let mut f = Fanout::default();
        j.append(&out(b"abc"));
        f.subscribe(1, 0);
        f.subscribe(1, 3);
        assert!(pump(&mut f, &j, 0).is_empty());
        j.append(&out(b"d"));
        f.unsubscribe(1);
        assert!(pump(&mut f, &j, 0).is_empty());
    }
}
