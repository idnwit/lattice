//! Spec constants and compile-time byte budget assertions of
//! `docs/specs/app_sdk/16-metrics.md` and
//! `docs/specs/app_sdk/16-metrics-encoding.md`.

use lattice_sync_state::MAX_TYPE_NAME_BYTES;

/// Sampling interval between ticks in milliseconds (`MX_INTERVAL`).
pub const MX_INTERVAL_MS: u64 = 5_000;

/// Retention window in ticks (`MX_HISTORY_TICKS`, 1 hour at 5 s).
pub const MX_HISTORY_TICKS: u32 = 720;

/// Reading age in intervals at which a reading is stale (`MX_STALE_TICKS`, 20 s).
pub const MX_STALE_TICKS: u32 = 4;

/// Maximum logical CPU entries kept per sample (`MX_MAX_CPUS`).
pub const MX_MAX_CPUS: usize = 256;

/// Maximum mount entries kept in `mounts` and per-sample `disks` (`MX_MAX_MOUNTS`).
pub const MX_MAX_MOUNTS: usize = 16;

/// Maximum mount-point path length in UTF-8 bytes (`MX_MAX_MOUNT_PATH_BYTES`).
pub const MX_MAX_MOUNT_PATH_BYTES: usize = 256;

/// Maximum CPU busy share in hundredths of a percent (`100.00%`).
pub const MX_MAX_CPU_HUNDREDTHS: u16 = 10_000;

/// Worker metrics stream name (`MX-39`).
pub const METRICS_STREAM: &str = "/metrics";

/// Schema version of the `/metrics` stream family (`MX-41`, `MXE-1`).
pub const METRICS_SCHEMA_VERSION: u32 = 1;

/// Domain type name of the `/metrics` root node (`MXE-1`).
pub const METRICS_DOMAIN_TYPE: &str = "metrics_history";

pub(crate) const MX_HISTORY_TICKS_USIZE: usize = MX_HISTORY_TICKS as usize;

// Verified in `lattice-sync-owner`, `lattice-sync-replica`, and
// `lattice-wasm-runtime`: 1 MiB minus 64-byte sync envelope reserve.
pub(crate) const VERIFIED_MAX_SNAPSHOT_BYTES: usize = 1_048_512;
#[cfg(test)]
pub(crate) const VERIFIED_MAX_FRAME_LEN: usize = 1_048_576;

const VARINT_2BYTE_LIMIT: usize = 16_384;
const SAMPLE_FIXED_WORST_BYTES: usize = 80;
const SAMPLE_PER_CPU_WORST_BYTES: usize = 3;
const SAMPLE_PER_DISK_WORST_BYTES: usize = 21;
const MOUNT_TABLE_HEADER_BYTES: usize = 2;
const MOUNT_ENTRY_LEN_BYTES: usize = 2;
const SNAPSHOT_HEADER_BYTES: usize = 12;
const DOMAIN_NODE_ENVELOPE_BYTES: usize = 64;

/// Worst-case encoded bytes of one `Sample` (`80 + 3 * MX_MAX_CPUS + 21 * MX_MAX_MOUNTS`).
pub(crate) const WORST_SAMPLE_BYTES: usize = SAMPLE_FIXED_WORST_BYTES
    + SAMPLE_PER_CPU_WORST_BYTES * MX_MAX_CPUS
    + SAMPLE_PER_DISK_WORST_BYTES * MX_MAX_MOUNTS;

/// Worst-case encoded bytes of the mount table (`2 + M * (2 + MX_MAX_MOUNT_PATH_BYTES)`).
pub(crate) const WORST_MOUNT_TABLE_BYTES: usize =
    MOUNT_TABLE_HEADER_BYTES + MX_MAX_MOUNTS * (MOUNT_ENTRY_LEN_BYTES + MX_MAX_MOUNT_PATH_BYTES);

/// Worst-case encoded snapshot plus domain-node envelope per MXE-10.
pub(crate) const WORST_SNAPSHOT_WITH_ENVELOPE_BYTES: usize = MX_HISTORY_TICKS_USIZE
    * WORST_SAMPLE_BYTES
    + WORST_MOUNT_TABLE_BYTES
    + SNAPSHOT_HEADER_BYTES
    + DOMAIN_NODE_ENVELOPE_BYTES;

/// Worst-case encoded `Patch` payload (`new_mounts` + one `Sample`, MXE-13).
pub(crate) const WORST_PATCH_BYTES: usize = WORST_MOUNT_TABLE_BYTES + WORST_SAMPLE_BYTES;

const _: () = {
    assert!(MX_INTERVAL_MS == 5_000, "MX_INTERVAL is 5000 ms");
    assert!(MX_HISTORY_TICKS == 720, "MX_HISTORY_TICKS is 720");
    assert!(MX_STALE_TICKS == 4, "MX_STALE_TICKS is 4");
    assert!(
        METRICS_DOMAIN_TYPE.len() <= MAX_TYPE_NAME_BYTES,
        "MXE-1 type name fits MAX_TYPE_NAME_BYTES"
    );
    assert!(
        MX_MAX_CPUS < VARINT_2BYTE_LIMIT,
        "MXE-12: MX_MAX_CPUS sequence length fits 2-byte varint"
    );
    assert!(
        MX_MAX_MOUNTS < VARINT_2BYTE_LIMIT,
        "MXE-12: MX_MAX_MOUNTS sequence length fits 2-byte varint"
    );
    assert!(
        MX_HISTORY_TICKS_USIZE < VARINT_2BYTE_LIMIT,
        "sample count fits 2-byte varint"
    );
    assert!(
        WORST_SNAPSHOT_WITH_ENVELOPE_BYTES <= VERIFIED_MAX_SNAPSHOT_BYTES,
        "MXE-10: worst-case snapshot plus envelope fits MAX_SNAPSHOT_BYTES"
    );
    assert!(
        WORST_PATCH_BYTES + DOMAIN_NODE_ENVELOPE_BYTES <= VERIFIED_MAX_SNAPSHOT_BYTES,
        "MXE-13: worst-case single patch fits within MAX_SNAPSHOT_BYTES and MAX_FRAME_LEN"
    );
};
