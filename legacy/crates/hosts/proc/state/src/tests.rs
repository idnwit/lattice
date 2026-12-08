//! The region core against the pre-D60 heap journal, and `resume` (14-proc-state.md ›
//! Verification; `.rules/verification.md`, journal row).

#![allow(
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    reason = "test oracle on small bounded values"
)]

mod model;

use std::collections::BTreeMap;

use proptest::prelude::*;
use proptest::test_runner::{Config, RngSeed};

use super::*;
use crate::core::CHUNK_HEAD;
use model::Journal;

/// Small chunks so a few entries fill the ring.
const TEST_CHUNK: usize = 64;
const DATA: u64 = (TEST_CHUNK - CHUNK_HEAD) as u64;
/// Encoded entry header: `kind u8, proc u64, len u32`.
const HDR: u64 = 13;

fn out(proc: u64, bytes: &[u8]) -> Entry {
    Entry::Out {
        proc,
        bytes: bytes.to_vec(),
    }
}

fn exit(proc: u64, code: i32) -> Entry {
    Entry::Exit {
        proc,
        status: Status::Code(code),
    }
}

fn heap(budget: u64) -> ProcState<Heap> {
    ProcState::create_with(b"i1", b"meta", budget, TEST_CHUNK).unwrap()
}

/// The fixed part of a test region (header, meta, process table), rounded up to a page.
const FIXED: u64 = 16 << 10;

/// The budget of a region with `n` test chunks.
fn budget_for(n: u64) -> u64 {
    FIXED + n * TEST_CHUNK as u64
}

/// Chunk slots that fit `budget` (rule 4).
fn slots(budget: u64) -> u64 {
    (budget - FIXED) / TEST_CHUNK as u64
}

fn drain(s: &ProcState<Heap>, mut from: u64) -> Vec<(u64, Entry)> {
    let mut got = Vec::new();
    while let Read::Entry {
        off, entry, next, ..
    } = s.read(from)
    {
        got.push((off, entry));
        from = next;
    }
    got
}

/// [`drain`] the way a subscriber reads: each read passes on the position hint.
fn drain_hinted(s: &ProcState<Heap>, mut from: u64) -> Vec<(u64, Entry)> {
    let (mut got, mut hint) = (Vec::new(), None);
    while let Read::Entry {
        off,
        entry,
        next,
        next_pos,
    } = s.read_at(from, hint)
    {
        got.push((off, entry));
        (from, hint) = (next, Some(next_pos));
    }
    got
}

/// A read without its position hint, to compare with the model.
fn plain(r: Read) -> Read {
    match r {
        Read::Entry {
            off, entry, next, ..
        } => Read::Entry {
            off,
            entry,
            next,
            next_pos: 0,
        },
        other => other,
    }
}

fn model_drain(j: &Journal, mut from: u64) -> Vec<(u64, Entry)> {
    let mut got = Vec::new();
    while let model::Read::Entry { off, entry, next } = j.read_from(from) {
        got.push((off, entry.clone()));
        from = next;
    }
    got
}

#[test]
fn entries_interleave_in_read_order_and_read_back() {
    let mut s = heap(budget_for(40));
    s.append(&out(1, b"a"));
    s.append(&out(2, b"bc"));
    s.append(&exit(2, 3));
    s.append(&out(1, b""));
    let want = vec![(0, out(1, b"a")), (1, out(2, b"bc")), (3, exit(2, 3))];
    assert_eq!(drain(&s, 0), want);
    assert_eq!(s.range(), (0, 11));
    assert_eq!(s.read(11), Read::Empty);
    assert_eq!(
        (s.id(), s.meta(), s.budget()),
        (&b"i1"[..], &b"meta"[..], budget_for(40))
    );
}

#[test]
fn a_full_ring_drops_the_oldest_chunk_and_reads_gap() {
    // 2 slots of 32 data bytes. Each entry is 13 + 10 encoded bytes.
    let mut s = heap(budget_for(2));
    for i in 0..4u8 {
        s.append(&out(1, &[i; 10]));
    }
    let (start, end) = s.range();
    assert_eq!(end, 40);
    assert!(start > 0, "the oldest entries dropped");
    assert_eq!(s.read(0), Read::Gap { new_start: start });
    assert_eq!(drain(&s, start).last(), Some(&(30, out(1, &[3; 10]))));
}

#[test]
fn an_out_longer_than_the_ring_keeps_its_tail_at_its_offset() {
    let mut s = heap(budget_for(2));
    let max = DATA * (slots(budget_for(2)) - 1) - HDR;
    s.append(&out(1, b"ab"));
    let big: Vec<u8> = (0..100u8).collect();
    s.append(&out(1, &big));
    let tail = big[100 - max as usize..].to_vec();
    assert_eq!(s.range(), (2 + 100 - max, 102));
    assert_eq!(
        s.read(2),
        Read::Gap {
            new_start: 2 + 100 - max
        }
    );
    assert_eq!(drain(&s, s.range().0), vec![(2 + 100 - max, out(1, &tail))]);
}

#[test]
fn trim_drops_history_and_offsets_keep_growing() {
    let mut s = heap(budget_for(40));
    s.append(&out(1, b"old"));
    s.append(&out(1, b"clear"));
    assert_eq!(s.trim(3), 3);
    assert_eq!(s.read(0), Read::Gap { new_start: 3 });
    s.append(&out(1, b"new"));
    assert_eq!(s.range(), (3, 11));
    assert_eq!(s.trim(99), 11);
    assert_eq!(s.read(11), Read::Empty);
}

#[test]
fn bad_budgets_ids_and_slots_are_refused() {
    let budget = |b| ProcState::<Heap>::create(b"i", b"", b).map(|_| ());
    // The smallest region: the fixed part, rounded up to 16 KiB, and two 64 KiB chunks.
    let min = (16 << 10) + 2 * (64 << 10);
    assert!(matches!(budget(0), Err(Error::Budget)));
    assert!(matches!(budget(min - 1), Err(Error::Budget)));
    assert!(budget(min).is_ok());
    assert!(matches!(budget(MAX_BUDGET + 1), Err(Error::Budget)));
    assert!(matches!(
        ProcState::<Heap>::create(b"", b"", 8),
        Err(Error::Budget)
    ));
    let mut s = heap(budget_for(2));
    for id in 0..u64::from(PROC_SLOTS) {
        s.add_proc(&Proc::new(id, 1, None, (80, 24))).unwrap();
    }
    let full = s.add_proc(&Proc::new(99, 1, None, (80, 24)));
    assert_eq!(full.map_err(|e| e.code()), Err("proc.slots"));
}

#[test]
fn a_damaged_region_does_not_resume() {
    let s = heap(budget_for(3));
    let bytes = s.storage().bytes().to_vec();
    let mut magic = bytes.clone();
    magic[0] = b'X';
    let mut version = bytes.clone();
    version[8] = 9;
    let short = bytes[..bytes.len() - 1].to_vec();
    for (name, b) in [("magic", magic), ("version", version), ("length", short)] {
        let got = ProcState::resume(Heap::from_bytes(b));
        assert!(matches!(got, Err(Error::Layout(_))), "case={name}");
    }
}

#[test]
fn a_shm_region_resumes_from_a_second_fd() {
    let mut s = ProcState::<Shm>::create(b"i9", b"m", 1 << 20).unwrap();
    s.append(&out(1, b"kept"));
    s.add_proc(&Proc::new(1, 42, Some(7), (80, 24))).unwrap();
    let fd = rustix::io::dup(s.storage().fd()).unwrap();
    let want = (s.range(), s.procs());
    drop(s);
    let s = ProcState::resume(Shm::open(fd).unwrap()).unwrap();
    assert_eq!((s.range(), s.procs()), want);
    assert_eq!(
        s.read(0),
        Read::Entry {
            off: 0,
            entry: out(1, b"kept"),
            next: 4,
            next_pos: 17,
        }
    );
}

#[derive(Debug, Clone)]
enum Op {
    Out(u64, usize),
    Exit(u64, i32),
    Trim(u64),
    Read(u64),
    Spawn(u64),
    Exited(u64, i32),
}

/// Ops whose `Out` fits the ring (`len ≤ max_payload`), so the model never cuts one.
fn ops(max: usize) -> impl Strategy<Value = Vec<Op>> {
    let op = prop_oneof![
        4 => (1u64..3, 1..=max).prop_map(|(p, n)| Op::Out(p, n)),
        1 => (1u64..3, any::<i32>()).prop_map(|(p, c)| Op::Exit(p, c)),
        1 => (0u64..600).prop_map(Op::Trim),
        2 => (0u64..600).prop_map(Op::Read),
        1 => (1u64..8).prop_map(Op::Spawn),
        1 => (1u64..8, any::<i32>()).prop_map(|(p, c)| Op::Exited(p, c)),
    ];
    proptest::collection::vec(op, 1..120)
}

fn budget_and_ops() -> impl Strategy<Value = (u64, Vec<Op>)> {
    (2u64..8, 0u64..64).prop_flat_map(|(n, extra)| {
        let b = budget_for(n) + extra;
        let max = DATA * (slots(b) - 1) - HDR;
        (Just(b), ops(max as usize))
    })
}

/// Lockstep driver: the region, the heap journal with the region's data capacity as its
/// budget, and the history of encoded stream positions (independent recompute).
struct Lockstep {
    s: ProcState<Heap>,
    m: Journal,
    /// `(off, stream position)` of every entry ever appended.
    history: Vec<(u64, u64)>,
    write_pos: u64,
    /// The highest `start_off` a `Trim` gave.
    trim_floor: u64,
    procs: BTreeMap<u64, Proc>,
    byte: u8,
}

impl Lockstep {
    fn new(budget: u64) -> Self {
        Self {
            s: heap(budget),
            m: Journal::new(b"i1".to_vec(), Vec::new(), slots(budget) * DATA),
            history: Vec::new(),
            write_pos: 0,
            trim_floor: 0,
            procs: BTreeMap::new(),
            byte: 0,
        }
    }

    fn push(&mut self, e: Entry, enc: u64) {
        self.history.push((self.m.end_off(), self.write_pos));
        self.write_pos += enc;
        self.s.append(&e);
        self.m.push(e);
    }

    fn step(&mut self, op: Op) -> Result<(), TestCaseError> {
        match op {
            Op::Out(p, n) => {
                self.byte = self.byte.wrapping_add(1);
                self.push(out(p, &vec![self.byte; n]), HDR + n as u64);
            }
            Op::Exit(p, c) => self.push(exit(p, c), HDR + 5),
            Op::Trim(upto) => {
                let before = self.s.range().0;
                let want = self.m.trim(upto).max(before);
                prop_assert_eq!(self.s.trim(upto), want);
                self.trim_floor = want;
            }
            Op::Read(from) => self.check_read(from)?,
            Op::Spawn(id) => {
                let p = Proc::new(id, 100 + id as u32, Some(id as i32), (80, 24));
                if self.procs.insert(id, p).is_none() {
                    self.s.add_proc(&p).unwrap();
                } else {
                    self.s.update_proc(&p);
                }
            }
            Op::Exited(id, c) => {
                if let Some(p) = self.procs.get_mut(&id) {
                    *p = p.exited(Status::Signal(c));
                    prop_assert!(self.s.update_proc(p));
                }
            }
        }
        Ok(())
    }

    fn check_read(&self, from: u64) -> Result<(), TestCaseError> {
        let start = self.s.range().0;
        let want = if from < start {
            Read::Gap { new_start: start }
        } else {
            match self.m.read_from(from) {
                model::Read::Entry { off, entry, next } => Read::Entry {
                    off,
                    entry: entry.clone(),
                    next,
                    next_pos: 0,
                },
                _ => Read::Empty,
            }
        };
        prop_assert_eq!(plain(self.s.read(from)), want, "from={}", from);
        Ok(())
    }

    /// Invariants after every step.
    fn check(&self, budget: u64, last: (u64, u64)) -> Result<(), TestCaseError> {
        let (start, end) = self.s.range();
        prop_assert_eq!(end, self.m.end_off());
        prop_assert!(start <= end && start >= last.0 && end >= last.1);
        // Rule 4: the region and the bytes it keeps fit the budget.
        prop_assert!(self.s.storage().bytes().len() as u64 <= budget);
        prop_assert!(end - start <= budget);
        // Oldest first: a suffix of what the heap journal keeps within the data capacity,
        // starting on an entry boundary.
        prop_assert!(start >= self.m.start_off());
        prop_assert!(start == end || self.history.iter().any(|(off, _)| *off == start));
        // Internal: every untrimmed entry in the newest N - 1 chunks of data is kept.
        let floor = self.write_pos.saturating_sub(DATA * (slots(budget) - 1));
        for (off, pos) in &self.history {
            if *pos >= floor && *off >= self.trim_floor {
                prop_assert!(*off >= start, "entry at {} pos {} dropped", off, pos);
            }
        }
        // Same entries as the model from start_off on; Gap below it.
        prop_assert_eq!(drain(&self.s, start), model_drain(&self.m, start));
        prop_assert_eq!(drain_hinted(&self.s, start), model_drain(&self.m, start));
        if start > 0 {
            prop_assert_eq!(self.s.read(start - 1), Read::Gap { new_start: start });
        }
        prop_assert_eq!(
            self.s.procs(),
            self.procs.values().copied().collect::<Vec<_>>()
        );
        Ok(())
    }
}

proptest! {
    #![proptest_config(Config { cases: 512, rng_seed: RngSeed::Fixed(0x1a7_57a7e), ..Config::default() })]

    #[test]
    fn region_matches_the_heap_journal((budget, ops) in budget_and_ops()) {
        let mut l = Lockstep::new(budget);
        let mut last = (0, 0);
        for op in ops {
            l.step(op)?;
            l.check(budget, last)?;
            last = l.s.range();
        }
    }

    #[test]
    fn a_region_resumes_from_its_bytes((budget, ops) in budget_and_ops(), big in 0usize..300) {
        let mut l = Lockstep::new(budget);
        for op in ops {
            l.step(op)?;
        }
        // An oversized `Out` too: resume must accept every reachable region.
        l.s.append(&out(1, &vec![7; big]));
        let bytes = l.s.storage().bytes().to_vec();
        let mut r = ProcState::resume(Heap::from_bytes(bytes)).unwrap();
        prop_assert_eq!(r.range(), l.s.range());
        prop_assert_eq!(drain(&r, r.range().0), drain(&l.s, l.s.range().0));
        prop_assert_eq!(r.procs(), l.s.procs());
        prop_assert_eq!((r.id(), r.meta(), r.budget()), (l.s.id(), l.s.meta(), budget));
        r.append(&out(2, b"after"));
        l.s.append(&out(2, b"after"));
        prop_assert_eq!(r.storage().bytes(), l.s.storage().bytes());
    }
}
