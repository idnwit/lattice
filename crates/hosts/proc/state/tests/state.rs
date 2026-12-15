//! Rule tests for the `latticed-proc` journal and process-table core
//! (LP-22 through LP-36, LP-44 through LP-46).

#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "test harness helpers: a failure should abort the test"
)]

use lattice_proc_ipc::{
    CloseMode, EntryKind, Epoch, ExitStatus, JournalId, MAX_SPAWN_ARG_BYTES, MAX_SPAWN_ARGS,
    Offset, PROC_JOURNAL_BUDGET_MAX, PROC_MAX_META_BYTES, PROC_MIN_JOURNAL_BUDGET, ProcId, ProcRef,
    Seq, Size, SpawnSpec,
};
use lattice_proc_state::{
    PROC_OUTPUT_CHUNK_MAX_BYTES, PROC_OUTPUT_TAIL_MAX_BYTES, PROC_SLOTS, ProcCore, StateError,
};

fn journal(byte: u8) -> JournalId {
    JournalId::from_bytes([byte; 16])
}

fn proc_id(raw: u64) -> ProcId {
    ProcId::try_new(raw).unwrap()
}

fn epoch(raw: u64) -> Epoch {
    Epoch::try_new(raw).unwrap()
}

fn size(cols: u16, rows: u16) -> Size {
    Size::try_new(cols, rows).unwrap()
}

fn spawn_spec(journal: JournalId, proc: u64, epoch_raw: u64) -> SpawnSpec {
    SpawnSpec::try_new(
        journal,
        "shell".to_owned(),
        vec!["/bin/sh".to_owned(), "-l".to_owned()],
        vec!["TERM=xterm-256color".to_owned()],
        "/".to_owned(),
        80,
        24,
        proc_id(proc),
        epoch(epoch_raw),
    )
    .unwrap()
}

fn open_core() -> (ProcCore, JournalId) {
    let mut core = ProcCore::new();
    let id = journal(1);
    core.open(id, b"meta".to_vec(), PROC_MIN_JOURNAL_BUDGET)
        .unwrap();
    (core, id)
}

fn started_core() -> (ProcCore, JournalId, ProcRef) {
    let (mut core, id) = open_core();
    let info = core.spawn(&spawn_spec(id, 1, 1), 4242).unwrap();
    (core, id, info.proc_ref())
}

#[test]
fn lp_23_open_creates_one_journal_and_rejects_duplicates() {
    let mut core = ProcCore::new();
    let id = journal(4);
    let info = core
        .open(id, b"meta".to_vec(), PROC_OUTPUT_TAIL_MAX_BYTES)
        .unwrap();
    assert_eq!(info.journal(), id);
    assert_eq!(info.meta(), b"meta".as_slice());
    assert_eq!(info.start_off(), Offset::new(0));
    assert_eq!(info.end_off(), Offset::new(0));
    assert_eq!(info.start_seq(), Seq::new(0));
    assert_eq!(info.next_seq(), Seq::new(0));
    assert!(info.processes().is_empty());
    assert_eq!(
        core.open(id, Vec::new(), PROC_MIN_JOURNAL_BUDGET),
        Err(StateError::JournalExists)
    );
    assert_eq!(
        core.journal_info(&journal(9)),
        Err(StateError::NoSuchJournal)
    );
}

#[test]
fn lp_24_open_budget_and_meta_bounds() {
    let mut core = ProcCore::new();
    assert!(
        core.open(journal(1), Vec::new(), PROC_MIN_JOURNAL_BUDGET)
            .is_ok()
    );
    assert!(
        core.open(journal(2), Vec::new(), PROC_JOURNAL_BUDGET_MAX)
            .is_ok()
    );
    assert_eq!(
        core.open(journal(3), Vec::new(), PROC_MIN_JOURNAL_BUDGET - 1),
        Err(StateError::InvalidBudget)
    );
    assert_eq!(
        core.open(journal(4), Vec::new(), PROC_JOURNAL_BUDGET_MAX + 1),
        Err(StateError::InvalidBudget)
    );
    assert!(
        core.open(
            journal(5),
            vec![0; PROC_MAX_META_BYTES],
            PROC_MIN_JOURNAL_BUDGET
        )
        .is_ok()
    );
    assert_eq!(
        core.open(
            journal(6),
            vec![0; PROC_MAX_META_BYTES + 1],
            PROC_MIN_JOURNAL_BUDGET
        ),
        Err(StateError::InvalidMeta)
    );
    assert_eq!(StateError::InvalidBudget.wire_code().raw(), 2);
    assert_eq!(StateError::InvalidBudget.message(), "proc.budget");
    assert_eq!(StateError::InvalidMeta.message(), "proc.meta");
}

#[test]
fn lp_25_records_take_contiguous_seq_and_absolute_offsets() {
    let (mut core, id, proc_ref) = started_core();
    let first = core
        .append_output(&id, proc_ref, b"hello".to_vec())
        .unwrap()
        .unwrap();
    assert_eq!(first.offset(), Offset::new(0));
    assert_eq!(first.seq(), Seq::new(0));
    assert_eq!(first.proc_ref(), proc_ref);
    assert_eq!(
        first.kind(),
        &EntryKind::Output {
            bytes: b"hello".to_vec()
        }
    );
    assert_eq!(first.encoded().len() as u64, 10);
    let second = core
        .append_output(&id, proc_ref, b"world".to_vec())
        .unwrap()
        .unwrap();
    assert_eq!(second.offset(), Offset::new(10));
    assert_eq!(second.seq(), Seq::new(1));
    let exit = core
        .append_exit(&id, proc_ref, ExitStatus::Code(7))
        .unwrap();
    assert_eq!(exit.offset(), Offset::new(20));
    assert_eq!(exit.seq(), Seq::new(2));
    let info = core.journal_info(&id).unwrap();
    assert_eq!(info.start_off(), Offset::new(0));
    assert_eq!(info.end_off(), Offset::new(26));
    assert_eq!(info.start_seq(), Seq::new(0));
    assert_eq!(info.next_seq(), Seq::new(3));
    assert_eq!(info.processes()[0].exit(), Some(ExitStatus::Code(7)));
}

#[test]
fn lp_25_empty_output_is_not_stored() {
    let (mut core, id, proc_ref) = started_core();
    assert_eq!(core.append_output(&id, proc_ref, Vec::new()), Ok(None));
    let info = core.journal_info(&id).unwrap();
    assert_eq!(
        (info.start_off(), info.end_off()),
        (Offset::new(0), Offset::new(0))
    );
    assert_eq!(
        (info.start_seq(), info.next_seq()),
        (Seq::new(0), Seq::new(0))
    );
    let read = core.read_from(&id, Offset::new(0)).unwrap();
    assert_eq!(read.gap(), None);
    assert!(read.records().is_empty());
}

#[test]
fn lp_26_budget_evicts_oldest_records_at_boundaries() {
    let mut core = ProcCore::new();
    let id = journal(2);
    core.open(id, Vec::new(), PROC_MIN_JOURNAL_BUDGET).unwrap();
    let proc_ref = core.spawn(&spawn_spec(id, 1, 1), 10).unwrap().proc_ref();
    let chunk = vec![0x5A; PROC_OUTPUT_CHUNK_MAX_BYTES];
    let mut appended = Vec::new();
    while appended.len() < 10 {
        appended.push(
            core.append_output(&id, proc_ref, chunk.clone())
                .unwrap()
                .unwrap(),
        );
    }
    let info = core.journal_info(&id).unwrap();
    let kept: u64 = appended
        .iter()
        .filter(|record| record.offset() >= info.start_off())
        .map(|record| record.encoded().len() as u64)
        .sum();
    assert!(kept <= PROC_MIN_JOURNAL_BUDGET);
    let evicted = appended
        .iter()
        .filter(|record| record.offset() < info.start_off())
        .count();
    assert!(evicted > 0);
    assert_eq!(info.start_seq().raw(), evicted as u64);
    assert_eq!(info.start_off(), appended[evicted].offset());
    let read = core.read_from(&id, Offset::new(0)).unwrap();
    assert_eq!(read.gap(), Some(info.start_off()));
    assert_eq!(read.records()[0].offset(), info.start_off());
    assert_eq!(read.records()[0].seq(), info.start_seq());
    let last = read.records().last().unwrap();
    assert_eq!(
        last.offset().raw() + last.encoded().len() as u64,
        info.end_off().raw()
    );
}

#[test]
fn lp_28_trim_clamps_and_moves_start_at_record_boundaries() {
    let (mut core, id, proc_ref) = started_core();
    let a = core
        .append_output(&id, proc_ref, b"aa".to_vec())
        .unwrap()
        .unwrap();
    let b = core
        .append_output(&id, proc_ref, b"bb".to_vec())
        .unwrap()
        .unwrap();
    let c = core
        .append_output(&id, proc_ref, b"cc".to_vec())
        .unwrap()
        .unwrap();
    assert_eq!(core.trim(&id, Offset::new(0)), Ok(a.offset()));
    assert_eq!(
        core.trim(&id, Offset::new(a.offset().raw() + 1)),
        Ok(b.offset())
    );
    let read = core.read_from(&id, Offset::new(0)).unwrap();
    assert_eq!(read.gap(), Some(b.offset()));
    assert_eq!(read.records().len(), 2);
    assert_eq!(read.records()[0].seq(), b.seq());
    assert_eq!(
        core.trim(&id, Offset::new(u64::MAX)),
        Ok(Offset::new(c.offset().raw() + c.encoded().len() as u64))
    );
    let info = core.journal_info(&id).unwrap();
    assert_eq!(info.start_off(), info.end_off());
    assert_eq!(info.start_seq(), info.next_seq());
    assert_eq!(info.next_seq(), Seq::new(3));
    let all = core.read_from(&id, Offset::new(0)).unwrap();
    assert_eq!(all.gap(), Some(info.end_off()));
    assert!(all.records().is_empty());
}

#[test]
fn lp_22_subscribe_read_clamps_offsets_and_reports_gap() {
    let (mut core, id, proc_ref) = started_core();
    let a = core
        .append_output(&id, proc_ref, b"one".to_vec())
        .unwrap()
        .unwrap();
    let b = core
        .append_output(&id, proc_ref, b"two".to_vec())
        .unwrap()
        .unwrap();
    let c = core
        .append_output(&id, proc_ref, b"three".to_vec())
        .unwrap()
        .unwrap();
    let from_a = core.read_from(&id, a.offset()).unwrap();
    assert_eq!(from_a.gap(), None);
    assert_eq!(from_a.records().len(), 3);
    let mid = core
        .read_from(&id, Offset::new(a.offset().raw() + 1))
        .unwrap();
    assert_eq!(mid.gap(), None);
    assert_eq!(mid.records()[0].seq(), b.seq());
    let beyond = core
        .read_from(
            &id,
            Offset::new(c.offset().raw() + (c.encoded().len() as u64)),
        )
        .unwrap();
    assert_eq!(beyond.gap(), None);
    assert!(beyond.records().is_empty());
    let clamped = core.read_from(&id, Offset::new(u64::MAX)).unwrap();
    assert_eq!(clamped.gap(), None);
    assert!(clamped.records().is_empty());

    core.trim(&id, b.offset()).unwrap();
    let lagging = core.read_from(&id, a.offset()).unwrap();
    assert_eq!(lagging.gap(), Some(b.offset()));
    assert_eq!(lagging.records().len(), 2);
    assert_eq!(lagging.records()[0].offset(), b.offset());
    let at_start = core.read_from(&id, b.offset()).unwrap();
    assert_eq!(at_start.gap(), None);
    assert_eq!(at_start.records().len(), 2);
}

#[test]
fn lp_29_drop_removes_only_idle_journals() {
    let (mut core, id, proc_ref) = started_core();
    assert_eq!(core.drop_journal(&id), Err(StateError::Busy));
    core.append_exit(&id, proc_ref, ExitStatus::Signal(9))
        .unwrap();
    assert_eq!(core.drop_journal(&id), Ok(()));
    assert_eq!(core.journal_info(&id), Err(StateError::NoSuchJournal));
    assert_eq!(core.drop_journal(&id), Err(StateError::NoSuchJournal));
}

#[test]
fn lp_30_lp_31_spawn_records_process_fields_and_validates() {
    let (mut core, id) = open_core();
    let info = core.spawn(&spawn_spec(id, 7, 3), 4242).unwrap();
    assert_eq!(info.proc(), proc_id(7));
    assert_eq!(info.epoch(), epoch(3));
    assert_eq!(info.template().as_str(), "shell");
    assert_eq!(info.pid(), 4242);
    assert_eq!(info.size(), size(80, 24));
    assert_eq!(info.exit(), None);
    let record = core.live_process(&id, info.proc_ref()).unwrap();
    assert_eq!(record.proc(), proc_id(7));
    assert_eq!(record.epoch(), epoch(3));
    assert_eq!(record.proc_ref(), info.proc_ref());
    assert_eq!(record.template().as_str(), "shell");
    assert_eq!(
        (record.pid(), record.pgid(), record.session()),
        (4242, 4242, 4242)
    );
    assert_eq!(record.size(), size(80, 24));
    assert!(record.is_live());
    assert_eq!(record.exit(), None);
    let journal_after = core.journal_info(&id).unwrap();
    assert_eq!(
        (journal_after.end_off(), journal_after.next_seq()),
        (Offset::new(0), Seq::new(0))
    );
}

#[test]
fn lp_31_spawn_rejections_follow_the_rule() {
    let missing = ProcCore::new().spawn(&spawn_spec(journal(9), 1, 1), 10);
    assert_eq!(missing, Err(StateError::NoSuchJournal));

    let (mut core, id, _) = started_core();
    assert_eq!(
        core.spawn(&spawn_spec(id, 1, 2), 11),
        Err(StateError::SpawnDuplicate)
    );
    assert_eq!(
        core.spawn(&spawn_spec(id, 2, 1), 11),
        Err(StateError::StaleEpoch)
    );
    assert_eq!(StateError::SpawnDuplicate.wire_code().raw(), 7);
    assert_eq!(StateError::StaleEpoch.wire_code().raw(), 8);

    let bad_argv = SpawnSpec::try_new(
        id,
        "shell".to_owned(),
        Vec::new(),
        Vec::new(),
        "/".to_owned(),
        80,
        24,
        proc_id(3),
        epoch(2),
    )
    .unwrap();
    assert_eq!(core.spawn(&bad_argv, 12), Err(StateError::InvalidArgv));

    let bad_size = SpawnSpec::try_new(
        id,
        "shell".to_owned(),
        vec!["sh".to_owned()],
        Vec::new(),
        "/".to_owned(),
        0,
        24,
        proc_id(3),
        epoch(2),
    )
    .unwrap();
    assert_eq!(core.spawn(&bad_size, 12), Err(StateError::InvalidSize));

    let bad_template = SpawnSpec::try_new(
        id,
        "Bad".to_owned(),
        vec!["sh".to_owned()],
        Vec::new(),
        "/".to_owned(),
        80,
        24,
        proc_id(3),
        epoch(2),
    )
    .unwrap();
    assert_eq!(
        core.spawn(&bad_template, 12),
        Err(StateError::InvalidTemplate)
    );
}

#[test]
fn lp_31_spawn_checks_argv_count_and_arg_length_bounds() {
    let (mut core, id) = open_core();
    let max_args = vec!["x".to_owned(); MAX_SPAWN_ARGS];
    let ok_args = SpawnSpec::try_new(
        id,
        "shell".to_owned(),
        max_args,
        Vec::new(),
        "/".to_owned(),
        80,
        24,
        proc_id(1),
        epoch(1),
    )
    .unwrap();
    assert!(core.spawn(&ok_args, 10).is_ok());

    let too_many_args = vec!["x".to_owned(); MAX_SPAWN_ARGS + 1];
    let bad_args = SpawnSpec::try_new(
        id,
        "shell".to_owned(),
        too_many_args,
        Vec::new(),
        "/".to_owned(),
        80,
        24,
        proc_id(2),
        epoch(2),
    )
    .unwrap();
    assert_eq!(core.spawn(&bad_args, 11), Err(StateError::InvalidArgv));

    let max_arg = "a".repeat(MAX_SPAWN_ARG_BYTES);
    let ok_arg = SpawnSpec::try_new(
        id,
        "shell".to_owned(),
        vec![max_arg],
        Vec::new(),
        "/".to_owned(),
        80,
        24,
        proc_id(2),
        epoch(2),
    )
    .unwrap();
    assert!(core.spawn(&ok_arg, 11).is_ok());

    let too_long = "a".repeat(MAX_SPAWN_ARG_BYTES + 1);
    let bad_arg = SpawnSpec::try_new(
        id,
        "shell".to_owned(),
        vec![too_long],
        Vec::new(),
        "/".to_owned(),
        80,
        24,
        proc_id(3),
        epoch(3),
    )
    .unwrap();
    assert_eq!(core.spawn(&bad_arg, 12), Err(StateError::InvalidArgv));
}

#[test]
fn lp_31_process_table_caps_at_slots_including_exited() {
    let (mut core, id) = open_core();
    let mut first_ref = None;
    for index in 0..PROC_SLOTS {
        let spec = spawn_spec(id, (index as u64) + 1, (index as u64) + 1);
        let info = core.spawn(&spec, 1000 + index as u32).unwrap();
        first_ref.get_or_insert(info.proc_ref());
    }
    let extra = spawn_spec(id, 999, 999);
    let error = core.spawn(&extra, 5000).unwrap_err();
    assert_eq!(error, StateError::SpawnSlots);
    assert_eq!(error.wire_code().raw(), 7);
    assert_eq!(error.message(), "proc.slots");
    core.append_exit(&id, first_ref.unwrap(), ExitStatus::Code(0))
        .unwrap();
    assert_eq!(core.spawn(&extra, 5000), Err(StateError::SpawnSlots));
}

#[test]
fn lp_34_process_ref_errors_cover_unknown_stale_and_exited() {
    let (mut core, id, proc_ref) = started_core();
    let unknown = ProcRef::new(proc_id(99), epoch(1));
    assert_eq!(core.live_process(&id, unknown), Err(StateError::NoSuchProc));
    let stale = ProcRef::new(proc_ref.proc(), epoch(2));
    assert_eq!(core.live_process(&id, stale), Err(StateError::StaleEpoch));
    core.append_exit(&id, proc_ref, ExitStatus::Code(0))
        .unwrap();
    assert_eq!(
        core.live_process(&id, proc_ref),
        Err(StateError::NoSuchProc)
    );
    assert_eq!(
        core.append_output(&id, proc_ref, b"x".to_vec()),
        Err(StateError::NoSuchProc)
    );
    assert_eq!(
        core.append_exit(&id, proc_ref, ExitStatus::Code(0)),
        Err(StateError::NoSuchProc)
    );
    assert_eq!(
        core.resize(&id, proc_ref, size(90, 30)),
        Err(StateError::NoSuchProc)
    );
}

#[test]
fn lp_34_resize_updates_record_and_appends_a_resize_record() {
    let (mut core, id, proc_ref) = started_core();
    let record = core.resize(&id, proc_ref, size(120, 40)).unwrap();
    assert_eq!(
        record.kind(),
        &EntryKind::Resize {
            size: size(120, 40)
        }
    );
    assert_eq!(record.proc_ref(), proc_ref);
    let process = core.live_process(&id, proc_ref).unwrap();
    assert_eq!(process.size(), size(120, 40));
    let read = core.read_from(&id, Offset::new(0)).unwrap();
    assert_eq!(read.records().len(), 1);
    assert_eq!(read.records()[0].kind(), record.kind());
}

#[test]
fn lp_35_lp_36_output_cap_and_errors() {
    let (mut core, id, proc_ref) = started_core();
    let oversized = vec![0u8; PROC_OUTPUT_CHUNK_MAX_BYTES + 1];
    assert_eq!(
        core.append_output(&id, proc_ref, oversized),
        Err(StateError::OutputTooLarge)
    );
    let info = core.journal_info(&id).unwrap();
    assert_eq!(info.end_off(), Offset::new(0));
    assert_eq!(BytesLen::of(&core, &id), 0);
}

struct BytesLen;

impl BytesLen {
    fn of(core: &ProcCore, id: &JournalId) -> u64 {
        core.journal_info(id).unwrap().end_off().raw()
    }
}

#[test]
fn lp_44_lp_45_lp_46_close_wait_and_drop_lifecycle() {
    let (mut core, id, proc_ref) = started_core();
    assert_eq!(core.close(&id, CloseMode::Close), Ok(CloseMode::Close));
    assert_eq!(core.close(&id, CloseMode::Close), Ok(CloseMode::Close));
    assert_eq!(core.closing(&id), Ok(Some(CloseMode::Close)));
    assert_eq!(
        core.spawn(&spawn_spec(id, 2, 2), 11),
        Err(StateError::Closing)
    );
    assert_eq!(core.close(&id, CloseMode::Kill), Ok(CloseMode::Kill));
    assert_eq!(core.close(&id, CloseMode::Close), Ok(CloseMode::Kill));
    assert_eq!(core.closing(&id), Ok(Some(CloseMode::Kill)));
    assert_eq!(core.wait_ready(&id), Ok(false));
    assert_eq!(core.drop_journal(&id), Err(StateError::Busy));

    core.adopt_descendant(&id, 9001).unwrap();
    core.append_exit(&id, proc_ref, ExitStatus::Signal(9))
        .unwrap();
    assert_eq!(core.wait_ready(&id), Ok(false));
    assert_eq!(core.drop_journal(&id), Err(StateError::Busy));
    core.reap_descendant(&id, 9001).unwrap();
    assert_eq!(core.wait_ready(&id), Ok(true));
    assert_eq!(core.closing(&id), Ok(Some(CloseMode::Kill)));
    assert_eq!(
        core.spawn(&spawn_spec(id, 2, 2), 11),
        Err(StateError::Closing)
    );
    assert_eq!(core.drop_journal(&id), Ok(()));
}

#[test]
fn close_wait_drop_missing_journal_errors() {
    let mut core = ProcCore::new();
    let missing = journal(5);
    assert_eq!(
        core.close(&missing, CloseMode::Close),
        Err(StateError::NoSuchJournal)
    );
    assert_eq!(core.closing(&missing), Err(StateError::NoSuchJournal));
    assert_eq!(core.wait_ready(&missing), Err(StateError::NoSuchJournal));
    assert_eq!(
        core.adopt_descendant(&missing, 1),
        Err(StateError::NoSuchJournal)
    );
    assert_eq!(
        core.reap_descendant(&missing, 1),
        Err(StateError::NoSuchJournal)
    );
}

#[test]
fn lp_21_list_is_sorted_by_journal_and_processes_by_proc() {
    let mut core = ProcCore::new();
    let late = journal(9);
    let early = journal(1);
    core.open(late, b"late".to_vec(), PROC_MIN_JOURNAL_BUDGET)
        .unwrap();
    core.open(early, b"early".to_vec(), PROC_MIN_JOURNAL_BUDGET)
        .unwrap();
    core.spawn(&spawn_spec(late, 5, 1), 50).unwrap();
    core.spawn(&spawn_spec(late, 2, 2), 20).unwrap();
    let list = core.list().unwrap();
    assert_eq!(list[0].journal(), early);
    assert_eq!(list[1].journal(), late);
    let procs = list[1].processes();
    assert_eq!(procs[0].proc(), proc_id(2));
    assert_eq!(procs[1].proc(), proc_id(5));
    assert_eq!(
        core.journal_info(&early).unwrap().meta(),
        b"early".as_slice()
    );
}

#[test]
fn state_constants_match_the_spec() {
    assert_eq!(PROC_SLOTS, 64);
    assert_eq!(PROC_OUTPUT_CHUNK_MAX_BYTES, 16_384);
    assert_eq!(PROC_OUTPUT_TAIL_MAX_BYTES, 16_777_216);
}
