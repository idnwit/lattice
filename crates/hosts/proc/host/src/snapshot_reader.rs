//! Retained journal snapshot reading over a dedicated daemon subscription.

use std::collections::BTreeMap;
use std::path::Path;
use std::time::{Duration, Instant};

use lattice_proc_client::{ClientError, ProcClient};
use lattice_proc_ipc::{JournalId, JournalInfo, Offset, Reply};

use crate::error::ProcHostError;
use crate::snapshot::{EntrySnapshot, ProcessSnapshot, RecoverySnapshot};

/// Longest wait for one retained journal snapshot at startup.
const SNAPSHOT_TIMEOUT: Duration = Duration::from_secs(10);

/// Wait slice for snapshot event polling.
const SNAPSHOT_SLICE: Duration = Duration::from_millis(50);

/// Maximum replies examined per snapshot poll round.
const SNAPSHOT_BATCH: usize = 64;

/// Attempts when a concurrent trim moves the journal window.
const SNAPSHOT_RETRIES: usize = 4;

/// Reads the current snapshot of `journal` through a fresh connection.
///
/// # Errors
///
/// Daemon connection/list failure or a snapshot read failure.
pub fn read_recovery_snapshot(
    socket: &Path,
    journal: JournalId,
) -> Result<Option<RecoverySnapshot>, ProcHostError> {
    let mut client = ProcClient::connect(socket).map_err(ProcHostError::Client)?;
    let journals = client.list().map_err(ProcHostError::Client)?;
    let Some(info) = journals.into_iter().find(|info| info.journal() == journal) else {
        return Ok(None);
    };
    snapshot_journal(socket, &info).map(Some)
}

pub(crate) fn snapshot_journal(
    socket: &Path,
    initial: &JournalInfo,
) -> Result<RecoverySnapshot, ProcHostError> {
    let mut info = initial.clone();
    for _ in 0..SNAPSHOT_RETRIES {
        match snapshot_once(socket, &info) {
            Ok(snapshot) => return Ok(snapshot),
            Err(SnapshotError::Stale) => {
                let Some(fresh) = fresh_info(socket, info.journal())? else {
                    return Err(ProcHostError::Snapshot);
                };
                info = fresh;
            }
            Err(SnapshotError::Failed(error)) => return Err(error),
        }
    }
    Err(ProcHostError::Snapshot)
}

enum SnapshotError {
    Stale,
    Failed(ProcHostError),
}

fn snapshot_once(socket: &Path, info: &JournalInfo) -> Result<RecoverySnapshot, SnapshotError> {
    let processes = info
        .processes()
        .iter()
        .map(ProcessSnapshot::from_info)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| SnapshotError::Failed(ProcHostError::Snapshot))?;
    let start_seq = info.start_seq().raw();
    let next_seq = info.next_seq().raw();
    let expected = next_seq
        .checked_sub(start_seq)
        .ok_or(SnapshotError::Failed(ProcHostError::Snapshot))?;
    let mut gap = info.start_off().raw() > 0;
    let entries = read_retained_entries(socket, info, expected, &mut gap)?;
    RecoverySnapshot::try_new(
        info.start_off().raw(),
        info.end_off().raw(),
        start_seq,
        next_seq,
        processes,
        entries,
        gap,
    )
    .map_err(|_| SnapshotError::Failed(ProcHostError::Snapshot))
}

fn read_retained_entries(
    socket: &Path,
    info: &JournalInfo,
    expected: u64,
    gap: &mut bool,
) -> Result<Vec<EntrySnapshot>, SnapshotError> {
    if expected == 0 {
        return Ok(Vec::new());
    }
    let mut client =
        ProcClient::connect(socket).map_err(|e| SnapshotError::Failed(ProcHostError::Client(e)))?;
    client
        .subscribe(info.journal(), Offset::new(0))
        .map_err(|e| SnapshotError::Failed(ProcHostError::Client(e)))?;
    let deadline = Instant::now() + SNAPSHOT_TIMEOUT;
    let target = usize::try_from(expected).unwrap_or(usize::MAX);
    let mut entries = BTreeMap::new();
    while entries.len() < target {
        if Instant::now() >= deadline {
            if journal_moved(socket, info)? {
                return Err(SnapshotError::Stale);
            }
            return Err(SnapshotError::Failed(ProcHostError::Snapshot));
        }
        let stale = poll_snapshot_replies(&mut client, info, &mut entries, gap)?;
        if stale {
            return Err(SnapshotError::Stale);
        }
        if entries.len() >= target {
            break;
        }
        wait_snapshot(&mut client)?;
    }
    let entries = entries.into_values().collect::<Vec<_>>();
    if entries.len() != target {
        return Err(SnapshotError::Stale);
    }
    Ok(entries)
}

fn poll_snapshot_replies(
    client: &mut ProcClient,
    info: &JournalInfo,
    entries: &mut BTreeMap<u64, EntrySnapshot>,
    gap: &mut bool,
) -> Result<bool, SnapshotError> {
    let replies = match client.poll_events(SNAPSHOT_BATCH) {
        Ok(replies) => replies,
        Err(ClientError::Timeout) => Vec::new(),
        Err(error) => return Err(SnapshotError::Failed(ProcHostError::Client(error))),
    };
    collect_replies(&replies, info, entries, gap)
}

fn collect_replies(
    replies: &[Reply],
    info: &JournalInfo,
    entries: &mut BTreeMap<u64, EntrySnapshot>,
    gap: &mut bool,
) -> Result<bool, SnapshotError> {
    let start = info.start_seq().raw();
    let end = info.next_seq().raw();
    for reply in replies {
        match reply {
            Reply::Gap { new_start, .. } => {
                if new_start.raw() > info.start_off().raw() {
                    return Ok(true);
                }
                *gap = true;
            }
            Reply::Entry {
                journal,
                seq,
                proc,
                epoch,
                kind,
                ..
            } if *journal == info.journal() => {
                let seq_raw = seq.raw();
                if seq_raw < start || seq_raw >= end {
                    continue;
                }
                if let Ok(entry) = EntrySnapshot::from_ipc(seq_raw, proc.raw(), epoch.raw(), kind) {
                    entries.insert(seq_raw, entry);
                }
            }
            _ => {}
        }
    }
    Ok(false)
}

fn wait_snapshot(client: &mut ProcClient) -> Result<(), SnapshotError> {
    match client.wait_readable(SNAPSHOT_SLICE) {
        Ok(_) | Err(ClientError::Timeout) => Ok(()),
        Err(error) => Err(SnapshotError::Failed(ProcHostError::Client(error))),
    }
}

fn fresh_info(socket: &Path, journal: JournalId) -> Result<Option<JournalInfo>, ProcHostError> {
    let mut client = ProcClient::connect(socket).map_err(ProcHostError::Client)?;
    let journals = client.list().map_err(ProcHostError::Client)?;
    Ok(journals.into_iter().find(|info| info.journal() == journal))
}

fn journal_moved(socket: &Path, info: &JournalInfo) -> Result<bool, SnapshotError> {
    let Some(fresh) = fresh_info(socket, info.journal()).map_err(SnapshotError::Failed)? else {
        return Ok(true);
    };
    Ok(fresh.start_off() != info.start_off()
        || fresh.start_seq() != info.start_seq()
        || fresh.next_seq() != info.next_seq()
        || fresh.end_off() != info.end_off())
}
