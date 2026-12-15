//! Deterministic proptest state machine against a reference journal model:
//! budget eviction, trim boundaries, gap reads, ops without panic, empty
//! output skipped, and canonical record sizes (LP-22, LP-25, LP-26, LP-28).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    reason = "test harness helpers pull values from checked model records"
)]

use std::collections::VecDeque;

use lattice_proc_ipc::{
    EntryKind, Epoch, ExitStatus, JournalId, Offset, PROC_MIN_JOURNAL_BUDGET, ProcId, ProcRef,
    Size, SpawnSpec,
};
use lattice_proc_state::{
    PROC_OUTPUT_CHUNK_MAX_BYTES, ProcCore, ReadPlan, RetainedRecord, StateError,
};
use proptest::prelude::*;
use proptest::test_runner::RngSeed;

#[derive(Debug, Clone, PartialEq, Eq)]
enum ModelEvent {
    Output(Vec<u8>),
    Resize(u16, u16),
    Exit { is_signal: bool, value: i32 },
}

#[derive(Debug, Clone)]
struct ModelRecord {
    offset: u64,
    len: u64,
    seq: u64,
    proc_ref: ProcRef,
    event: ModelEvent,
}

struct ModelJournal {
    budget: u64,
    start_off: u64,
    end_off: u64,
    start_seq: u64,
    next_seq: u64,
    kept_bytes: u64,
    records: VecDeque<ModelRecord>,
}

impl ModelJournal {
    fn new(budget: u64) -> Self {
        Self {
            budget,
            start_off: 0,
            end_off: 0,
            start_seq: 0,
            next_seq: 0,
            kept_bytes: 0,
            records: VecDeque::new(),
        }
    }

    fn append(&mut self, proc_ref: ProcRef, event: ModelEvent, len: u64) -> Option<ModelRecord> {
        if matches!(&event, ModelEvent::Output(bytes) if bytes.is_empty()) {
            return None;
        }
        assert!(len <= self.budget, "single record fits its budget");
        let offset = self.end_off;
        let seq = self.next_seq;
        while self.kept_bytes + len > self.budget {
            let old = self.records.pop_front().expect("evictable record");
            self.kept_bytes -= old.len;
        }
        let record = ModelRecord {
            offset,
            len,
            seq,
            proc_ref,
            event,
        };
        self.records.push_back(record.clone());
        self.kept_bytes += len;
        self.end_off += len;
        self.next_seq += 1;
        if let Some(front) = self.records.front() {
            self.start_off = front.offset;
            self.start_seq = front.seq;
        } else {
            self.start_off = self.end_off;
            self.start_seq = self.next_seq;
        }
        Some(record)
    }

    fn trim(&mut self, upto: u64) -> u64 {
        let target = upto.min(self.end_off);
        if target <= self.start_off {
            return self.start_off;
        }
        while self
            .records
            .front()
            .is_some_and(|record| record.offset < target)
        {
            let old = self.records.pop_front().expect("dropped record");
            self.kept_bytes -= old.len;
        }
        match self.records.front() {
            Some(front) => {
                self.start_off = front.offset;
                self.start_seq = front.seq;
            }
            None => {
                self.start_off = self.end_off;
                self.start_seq = self.next_seq;
            }
        }
        self.start_off
    }

    fn check_read(&self, from_off: u64, got: &ReadPlan) {
        let clamp = from_off.min(self.end_off);
        let want_gap = (clamp < self.start_off).then_some(self.start_off);
        assert_eq!(got.gap().map(Offset::raw), want_gap, "from={from_off}");
        let want: Vec<&ModelRecord> = self
            .records
            .iter()
            .filter(|record| record.offset >= clamp)
            .collect();
        assert_eq!(got.records().len(), want.len(), "from={from_off}");
        for (index, record) in got.records().iter().enumerate() {
            check_record(record, want[index]);
        }
    }

    fn check_journal(&self, core: &ProcCore, id: &JournalId) {
        let info = core.journal_info(id).unwrap();
        assert_eq!(info.start_off().raw(), self.start_off);
        assert_eq!(info.end_off().raw(), self.end_off);
        assert_eq!(info.start_seq().raw(), self.start_seq);
        assert_eq!(info.next_seq().raw(), self.next_seq);
        assert!(self.start_off <= self.end_off);
        assert_eq!(
            self.kept_bytes,
            self.records.iter().map(|r| r.len).sum::<u64>()
        );
        assert!(self.kept_bytes <= self.budget);
        if let Some(front) = self.records.front() {
            assert_eq!(front.offset, self.start_off);
            assert_eq!(front.seq, self.start_seq);
        } else {
            assert_eq!(self.start_off, self.end_off);
            assert_eq!(self.start_seq, self.next_seq);
        }
        for pair in self.records.iter().collect::<Vec<_>>().windows(2) {
            assert_eq!(pair[0].offset + pair[0].len, pair[1].offset);
            assert_eq!(pair[0].seq + 1, pair[1].seq);
        }
        if let Some(last) = self.records.back() {
            assert_eq!(last.offset + last.len, self.end_off);
            assert_eq!(last.seq + 1, self.next_seq);
        }
        self.check_read(0, &core.read_from(id, Offset::new(0)).unwrap());
        self.check_read(
            self.end_off,
            &core.read_from(id, Offset::new(self.end_off)).unwrap(),
        );
    }
}

fn check_record(got: &RetainedRecord, want: &ModelRecord) {
    assert_eq!(got.offset().raw(), want.offset);
    assert_eq!(got.seq().raw(), want.seq);
    assert_eq!(got.proc_ref(), want.proc_ref);
    assert_eq!(got.encoded().len() as u64, want.len);
    match (got.kind(), &want.event) {
        (EntryKind::Output { bytes }, ModelEvent::Output(expected)) => {
            assert_eq!(bytes, expected);
            assert!(!bytes.is_empty());
        }
        (EntryKind::Resize { size }, ModelEvent::Resize(cols, rows)) => {
            assert_eq!((size.cols(), size.rows()), (*cols, *rows));
        }
        (EntryKind::Exit { status }, ModelEvent::Exit { is_signal, value }) => {
            let (kind, actual) = match status {
                ExitStatus::Code(code) => (0u8, *code),
                ExitStatus::Signal(signal) => (1u8, *signal),
            };
            assert_eq!((kind, actual), (u8::from(*is_signal), *value));
        }
        _ => panic!("event kind mismatch"),
    }
}

fn varint_len(mut value: u64) -> u64 {
    let mut bytes = 1u64;
    while value >= 128 {
        value /= 128;
        bytes += 1;
    }
    bytes
}

fn output_len(seq: u64, proc_ref: ProcRef, payload: u64) -> u64 {
    varint_len(seq)
        + varint_len(proc_ref.proc().raw())
        + varint_len(proc_ref.epoch().raw())
        + 1
        + varint_len(payload)
        + payload
}

fn resize_len(seq: u64, proc_ref: ProcRef, cols: u16, rows: u16) -> u64 {
    varint_len(seq)
        + varint_len(proc_ref.proc().raw())
        + varint_len(proc_ref.epoch().raw())
        + 1
        + varint_len(u64::from(cols))
        + varint_len(u64::from(rows))
}

fn exit_len(seq: u64, proc_ref: ProcRef, value: i32) -> u64 {
    let value = i64::from(value);
    let zigzag = ((value << 1) ^ (value >> 63)) as u64;
    varint_len(seq)
        + varint_len(proc_ref.proc().raw())
        + varint_len(proc_ref.epoch().raw())
        + 1
        + 1
        + varint_len(zigzag)
}

#[derive(Debug, Clone)]
enum Op {
    Output(usize),
    OversizedOutput,
    Resize(u16, u16),
    Trim(u64),
    Read(u64),
}

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        prop_oneof![
            Just(0usize),
            1usize..=8,
            9usize..=512,
            Just(PROC_OUTPUT_CHUNK_MAX_BYTES),
        ]
        .prop_map(Op::Output),
        Just(Op::OversizedOutput),
        (1u16..=4096, 1u16..=4096).prop_map(|(cols, rows)| Op::Resize(cols, rows)),
        prop_oneof![Just(0u64), 1u64..=300_000, Just(u64::MAX),].prop_map(Op::Trim),
        prop_oneof![Just(0u64), 1u64..=300_000, Just(u64::MAX),].prop_map(Op::Read),
    ]
}

fn budget() -> impl Strategy<Value = u64> {
    prop_oneof![
        Just(PROC_MIN_JOURNAL_BUDGET),
        (PROC_MIN_JOURNAL_BUDGET + 1)..=(PROC_MIN_JOURNAL_BUDGET + 40_000),
    ]
}

fn reference(proc_raw: u64, epoch_raw: u64) -> ProcRef {
    ProcRef::new(
        ProcId::try_new(proc_raw).unwrap(),
        Epoch::try_new(epoch_raw).unwrap(),
    )
}

fn start_core(id: JournalId, budget: u64, reference: ProcRef) -> ProcCore {
    let mut core = ProcCore::new();
    core.open(id, Vec::new(), budget).unwrap();
    let spec = SpawnSpec::try_new(
        id,
        "shell".to_owned(),
        vec!["sh".to_owned()],
        Vec::new(),
        "/".to_owned(),
        80,
        24,
        reference.proc(),
        reference.epoch(),
    )
    .unwrap();
    core.spawn(&spec, 42).unwrap();
    core
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 96,
        rng_seed: RngSeed::Fixed(0x5eed_0000_0000_00b1),
        ..ProptestConfig::default()
    })]

    #[test]
    fn journal_matches_reference_model(
        proc_raw in 1u64..=1_000_000,
        epoch_raw in 1u64..=1_000_000,
        budget in budget(),
        ops in prop::collection::vec(op(), 1..24),
    ) {
        let id = JournalId::from_bytes([3; 16]);
        let reference = reference(proc_raw, epoch_raw);
        let mut core = start_core(id, budget, reference);
        let mut model = ModelJournal::new(budget);
        for step in &ops {
            match step {
                Op::Output(len) => {
                    let bytes = vec![(*len % 251) as u8; *len];
                    let got = core.append_output(&id, reference, bytes.clone()).unwrap();
                    let expected_len = output_len(model.next_seq, reference, *len as u64);
                    let want = model.append(reference, ModelEvent::Output(bytes), expected_len);
                    match (got, want) {
                        (None, None) => {}
                        (Some(record), Some(wanted)) => check_record(&record, &wanted),
                        (got, want) => panic!("append mismatch: got={got:?} want={want:?}"),
                    }
                }
                Op::OversizedOutput => {
                    let bytes = vec![1u8; PROC_OUTPUT_CHUNK_MAX_BYTES + 1];
                    let error = core.append_output(&id, reference, bytes).unwrap_err();
                    prop_assert_eq!(error, StateError::OutputTooLarge);
                }
                Op::Resize(cols, rows) => {
                    let size = Size::try_new(*cols, *rows).unwrap();
                    let got = core.resize(&id, reference, size).unwrap();
                    let expected_len = resize_len(model.next_seq, reference, *cols, *rows);
                    let want = model
                        .append(reference, ModelEvent::Resize(*cols, *rows), expected_len)
                        .expect("resize record is stored");
                    check_record(&got, &want);
                }
                Op::Trim(upto) => {
                    let got = core.trim(&id, Offset::new(*upto)).unwrap().raw();
                    let want = model.trim(*upto);
                    prop_assert_eq!(got, want);
                }
                Op::Read(from_off) => {
                    let got = core.read_from(&id, Offset::new(*from_off)).unwrap();
                    model.check_read(*from_off, &got);
                }
            }
            model.check_journal(&core, &id);
        }
    }
    #[test]
    fn multi_byte_seq_proc_epoch_exit_and_eviction_match_model(
        proc_raw in 128u64..=5_000_000,
        epoch_raw in 128u64..=5_000_000,
        small_lens in prop::collection::vec(1usize..=2048, 130..=140),
        exit_signal in any::<bool>(),
        exit_value in -32i32..=32,
    ) {
        let id = JournalId::from_bytes([4; 16]);
        let reference = reference(proc_raw, epoch_raw);
        let budget = PROC_MIN_JOURNAL_BUDGET;
        let mut core = start_core(id, budget, reference);
        let mut model = ModelJournal::new(budget);
        // At least 130 steps put 26 maximum-size output records in the journal
        // (steps divisible by 5), so kept bytes always exceed the minimum
        // budget and eviction is guaranteed regardless of generated lengths.
        for (step, len) in small_lens.iter().enumerate() {
            if step % 5 == 0 {
                let bytes = vec![(step % 251) as u8; PROC_OUTPUT_CHUNK_MAX_BYTES];
                let got = core
                    .append_output(&id, reference, bytes.clone())
                    .unwrap()
                    .expect("nonempty output is stored");
                let encoded_len =
                    output_len(model.next_seq, reference, PROC_OUTPUT_CHUNK_MAX_BYTES as u64);
                let want = model
                    .append(reference, ModelEvent::Output(bytes), encoded_len)
                    .expect("output record is stored");
                check_record(&got, &want);
            } else if step % 7 == 0 {
                let cols = u16::try_from(1 + step % 4096).unwrap();
                let rows = u16::try_from(1 + (step * 7) % 4096).unwrap();
                let size = Size::try_new(cols, rows).unwrap();
                let got = core.resize(&id, reference, size).unwrap();
                let length = resize_len(model.next_seq, reference, cols, rows);
                let want = model
                    .append(reference, ModelEvent::Resize(cols, rows), length)
                    .expect("resize record is stored");
                check_record(&got, &want);
            } else {
                let bytes = vec![(step % 251) as u8; *len];
                let got = core
                    .append_output(&id, reference, bytes.clone())
                    .unwrap()
                    .expect("nonempty output is stored");
                let encoded_len = output_len(model.next_seq, reference, *len as u64);
                let want = model
                    .append(reference, ModelEvent::Output(bytes), encoded_len)
                    .expect("output record is stored");
                check_record(&got, &want);
            }
            if step % 10 == 0 {
                model.check_journal(&core, &id);
            }
        }
        let status = if exit_signal {
            ExitStatus::Signal(exit_value)
        } else {
            ExitStatus::Code(exit_value)
        };
        let got = core.append_exit(&id, reference, status).unwrap();
        let length = exit_len(model.next_seq, reference, exit_value);
        let want = model
            .append(
                reference,
                ModelEvent::Exit {
                    is_signal: exit_signal,
                    value: exit_value,
                },
                length,
            )
            .unwrap();
        check_record(&got, &want);
        model.check_journal(&core, &id);
        let info = core.journal_info(&id).unwrap();
        prop_assert_eq!(info.next_seq().raw(), model.next_seq);
        prop_assert!(model.next_seq >= 128);
        prop_assert!(model.start_seq > 0);
    }

}
