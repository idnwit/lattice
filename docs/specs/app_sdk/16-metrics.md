# Metrics

Status: draft
Owns: the worker metrics capability: the v1 metric set, units, sampling cadence, timestamps, in-memory retention, gaps, staleness, missing readings, and the `/metrics` stream.

Abstract: every worker samples a fixed set of host metrics every 5 s and keeps the last hour in memory. The worker publishes the retained history as one platform-owned sync stream, `/metrics`, replicated per [../core/04-sync-protocol.md](../core/04-sync-protocol.md). A reading that cannot be taken is missing, never zero. The exact history encoding, patch, validation, and byte budget live in [16-metrics-encoding.md](16-metrics-encoding.md).

```mermaid
flowchart LR
    kernel["worker kernel counters"] -- "every tick" --> sampler["worker sampler"]
    sampler -- "append sample, evict past window" --> stream["/metrics stream"]
    stream -- "sync" --> deck["deck replica"]
```

## Metric set

The v1 set is exactly these metrics; no other metric exists in v1.

| Metric | Fields | Unit | Definition |
|---|---|---|---|
| CPU | one value per logical CPU | hundredths of a percent, 0–10000 | Busy share of the interval since the previous counter read |
| Memory | `total`, `used`, `available` | bytes | `MemTotal`; `MemTotal − MemAvailable`; `MemAvailable` of `/proc/meminfo` |
| Swap | `total`, `used` | bytes | `SwapTotal`; `SwapTotal − SwapFree` of `/proc/meminfo` |
| Disk | `total`, `used` per included mount | bytes | `f_blocks × f_frsize`; `(f_blocks − f_bfree) × f_frsize` of `statvfs` |
| Load | `one`, `five`, `fifteen` | hundredths | The first three fields of `/proc/loadavg` as the kernel reports them |

- MX-1: The CPU metric reports one value per logical CPU as the kernel lists them, which implements the owner's CPU-per-core metric as top and htop show it.
- MX-2: A logical CPU is a `cpuN` line of `/proc/stat`, and its value sits at index `N` of the CPU list.
- MX-3: CPU busy time is `user + nice + system + irq + softirq + steal`; total time adds `idle + iowait`.
- MX-4: CPU busy share is `10000 × Δbusy / Δtotal` rounded to the nearest integer.
- MX-5: A negative `Δbusy` or `Δtotal` of a CPU, caused by a counter reset or hotplug, makes that CPU's value missing for that sample.
- MX-6: A CPU with zero `Δtotal` or no counter line has a missing value.
- MX-7: The first sample of a history has the whole CPU metric missing because no previous counter read exists.
- MX-8: `/proc/meminfo` kibibyte values convert to bytes by multiplying by 1024.
- MX-9: A mount is identified by its mount-point path as the worker sees it.
- MX-10: Disk metrics include only mounts whose source is a block device or whose filesystem type is `zfs`.
- MX-11: Pseudo, tmpfs, overlay, and network filesystems are excluded because they are neither.
- MX-12: Each block device yields one mount entry, keyed by the first mount point in `/proc/self/mountinfo` order.
- MX-13: Mount-point paths are exposed as the user-facing identity of a mount, because the worker and its decks belong to the same owner.
- MX-50: A `/proc/self/mountinfo` source field names a block device when it starts with `/dev/`.
- MX-51: Mount-point escapes `\040`, `\011`, `\012`, and `\134` decode to their bytes.
- MX-52: A mount whose decoded path exceeds `MX_MAX_MOUNT_PATH_BYTES` is not included, and its block device is keyed by its next mount point in bound.
- MX-54: A mount of filesystem type `squashfs` is not included, because a read-only image is always full.
- MX-55: Each ZFS pool, the mount source up to its first `/`, yields one entry keyed by its first mount point. Its used bytes are the sum over its first 64 distinct mounted datasets, snapshots excluded, its total adds the largest free space among them, and a missing dataset reading makes the entry missing and ends its readings for that sample.
- MX-56: A mount covered by a later mount on the same mount point is not included, because its path reaches the later one.

## Sampling and timestamps

| Constant | Meaning | Value |
|---|---|---|
| `MX_INTERVAL` | Time between two sampling ticks | 5000 ms |
| `MX_HISTORY_TICKS` | Retention window in ticks | 720 (1 h) |
| `MX_DISK_READ_TIMEOUT` | Longest wait for one disk reading | 100 ms |
| `MX_DISK_BUDGET` | Time per sample in which disk readings may start | 400 ms |
| `MX_STALE_TICKS` | Reading age, in intervals, at which a reading is stale | 4 (20 s) |

- MX-14: Tick `k` of a history starts at `started_at + k × MX_INTERVAL`.
- MX-15: `started_at` is the worker wall-clock time in Unix milliseconds when the history begins.
- MX-16: Tick times follow a worker monotonic clock that advances during system suspend, so wall-clock steps never reorder samples.
- MX-17: The timestamp of the sample of tick `k` is the start time of tick `k`.
- MX-18: The worker takes at most one sample per tick.
- MX-19: A sample not complete before the next tick starts is discarded, and its tick counts as missed.
- MX-20: Sampling runs whether or not any deck subscribes.
- MX-21: Sampling never blocks other worker work.

## Missing readings and partial samples

- MX-22: A metric that cannot be read is marked missing in its sample, never zero.
- MX-23: A sample with at least one missing metric or value is partial.
- MX-24: A missed tick appends no sample.
- MX-25: A disk reading not complete within `MX_DISK_READ_TIMEOUT` is missing, and a sample starts no disk reading once `MX_DISK_BUDGET` has passed, so a stalled filesystem never fails the tick.
- MX-53: After `k` consecutive timed-out readings of one mount, its next `2^(k-1)` samples skip that reading as missing; any reading that returns in time ends the wait. The wait has no cap, so a blocked host thread is added ever more rarely during an outage.
- MX-26: When the CPU count or mount count exceeds its bound, the sample keeps the first entries in bound and sets its truncation flag.

## Retention and gaps

- MX-27: History lives in worker memory only and is never written to disk.
- MX-28: The history keeps only samples whose tick is greater than the latest tick minus `MX_HISTORY_TICKS`.
- MX-29: A `latticed` or machine restart starts an empty history with a new `started_at`.
- MX-30: A consumer treats every tick before `started_at` inside its 1 h window as a gap.
- MX-31: A consumer treats every tick between two consecutive samples as a gap.
- MX-32: A consumer treats a missing metric or value in a sample as a gap for that metric only.
- MX-33: A consumer never interpolates across a gap and never draws a gap as zero.

## Staleness

- MX-34: The latest reading of a metric value supersedes every older reading of it.
- MX-35: A latest reading is stale when its age is at least `MX_STALE_TICKS × MX_INTERVAL` (20 s), and current while its age is below that.
- MX-36: Stale means 3 missed samples, because the third due sample counts as missed only once the fourth sample is due.
- MX-37: A consumer measures age at the current time as the tick distance to its latest applied sample plus its own monotonic time since applying that sample.
- MX-38: A metric value with no reading in the retained history is missing rather than stale.

## Stream

- MX-39: Every Linux worker owns exactly one metrics stream named `/metrics`.
- MX-40: The worker host is the sole writer, and deck writes do not exist.
- MX-41: `hello` for `/metrics` carries `schema_version` 1 per [../core/04-sync-state.md](../core/04-sync-state.md).
- MX-42: The stream incarnation is memory-only, so a worker restart allocates a fresh incarnation per [../core/04-sync-resume.md](../core/04-sync-resume.md).
- MX-43: Each sample commits as one delta batch holding one domain patch per [16-metrics-encoding.md](16-metrics-encoding.md).
- MX-44: Resume, snapshot, and journal bounds follow [../core/04-sync-resume.md](../core/04-sync-resume.md).
- MX-45: The current value of a metric is its latest reading in the history; no separate current-value node exists.

## Platforms

| Worker platform | Metrics |
|---|---|
| Linux | Available |
| Any other | Unavailable |

- MX-46: A non-Linux worker does not offer the `/metrics` stream.
- MX-47: A non-Linux worker neither samples nor retains metrics.

- MX-48: On Linux workers, the built-in `dev.lattice.stats` app samples host `/proc/stat`, `/proc/meminfo`, and `/proc/loadavg` values rather than cgroup-limit values.
- MX-49: The stats runner reads `/proc/self/mountinfo` through the `fs` read capability and calls `statvfs` per FS-69 of [04-fs-async.md](04-fs-async.md) on each included mount point; its manifest declares a global `statvfs` grant on the `/` prefix plus read on `/proc/self/mountinfo`. When the mount count exceeds `MX_MAX_MOUNTS`, the sample sets `disks_truncated` and skips new mounts past the cap.

## Open questions

None.
