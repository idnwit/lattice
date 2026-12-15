# lattice-proc-state

Sans-IO in-memory journal and process-table core of `latticed-proc` per
`docs/specs/operations/07-latticed-proc.md` (LP-23 through LP-36, LP-44
through LP-46) and `docs/specs/app_sdk/03-process.md` (PR-52). One owner
drives [`ProcCore`] through `&mut self`; it holds no locks, tasks, clocks,
channels, or OS resources and never parses terminal output.

## Quick start

```rust
use lattice_proc_ipc::{
    Epoch, JournalId, Offset, PROC_MIN_JOURNAL_BUDGET, ProcId, SpawnSpec,
};
use lattice_proc_state::ProcCore;

let journal = JournalId::try_new(&[0x22; 16]).expect("16 raw iid bytes");
let mut core = ProcCore::new();
core.open(journal, b"meta".to_vec(), PROC_MIN_JOURNAL_BUDGET).expect("open");
let spec = SpawnSpec::try_new(
    journal,
    "shell".to_owned(),
    vec!["/bin/sh".to_owned()],
    vec!["TERM=xterm-256color".to_owned()],
    "/".to_owned(),
    80,
    24,
    ProcId::try_new(1).expect("nonzero"),
    Epoch::try_new(1).expect("nonzero"),
)
.expect("valid env");
let started = core.spawn(&spec, 4242).expect("spawn recorded");
core.append_output(&journal, started.proc_ref(), b"$ ".to_vec()).expect("append");
let read = core.read_from(&journal, Offset::new(0)).expect("journal");
assert_eq!(read.gap(), None);
assert_eq!(read.records().len(), 1);
```

## Design

- [`ProcCore`] owns journals keyed by 16-byte `JournalId`. `open` enforces
  `PROC_MIN_JOURNAL_BUDGET..=PROC_JOURNAL_BUDGET_MAX` and the meta cap,
  rejects duplicate ids with `journal_exists`, and starts offsets and
  sequences at zero.
- Each journal stores canonical postcard bytes of `{ seq, proc, event }` of
  PR-52 (`0 = output`, `1 = exit`, `2 = resize`). A record starts at the
  current `end_off`, advances `end_off` by its stored byte length, and takes
  the next contiguous `seq`. Empty output is not stored.
- Kept record bytes never exceed the journal budget: the oldest records drop
  first at record boundaries. `start_off` and `start_seq` always name the
  oldest kept record, or equal `end_off` and `next_seq` when empty. `Trim`
  clamps to `[0, end_off]` and drops records starting before the clamp.
- `read_from` implements LP-22: clamp `from_off` to `[0, end_off]`, report a
  `Gap` with `new_start = start_off` when the clamp is below `start_off`,
  then return retained records whose start offset is at least the clamp in
  `seq` order.
- Each process record stores `proc`, `epoch`, `template`, `pid`, `pgid`,
  `session`, `size`, and optional exit status. `spawn` checks the LP-31
  order: journal closing, argv bounds, size bounds, `PROC_SLOTS`, duplicate
  proc, increasing epoch, template name. `Close` marks the journal closing
  for its lifetime and escalates close to kill without downgrading.
- `adopt_descendant` and `reap_descendant` let the daemon report adopted
  session descendants to the sans-IO core. `Wait` and `Drop` wait for every
  recorded process exit and no adopted descendant; `Drop` answers `busy`
  otherwise.
- Errors carry the stable `proc.*` messages and map to `ErrorCode` values;
  the daemon copies them into `Error{code, msg}` replies.

## Non-goals

- PTY syscalls, process spawning, signal delivery, and subreaper setup:
  the daemon adapter owns them behind `lattice-proc-sys`.
- IPC framing and message encoding: `lattice-proc-wire` and
  `lattice-proc-ipc` own them.
- Client fan-out buffers: the daemon owns per-client queues and disconnect
  thresholds.
