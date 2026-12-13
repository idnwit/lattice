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

- MX-1: A logical CPU is a `cpuN` line of `/proc/stat`, and its value sits at index `N` of the CPU list.
- MX-2: CPU busy time is `user + nice + system + irq + softirq + steal`; total time adds `idle + iowait`.
- MX-3: CPU busy share is `10000 × Δbusy / Δtotal` rounded to the nearest integer.
- MX-4: A CPU with zero `Δtotal` or no counter line has a missing value.
- MX-5: The first sample of a history has every CPU value missing because no previous counter read exists.
- MX-6: `/proc/meminfo` kibibyte values convert to bytes by multiplying by 1024.
- MX-7: A mount is identified by its mount-point path as the worker sees it.
- MX-39: Disk metrics include only mounts whose source is a block device.
- MX-40: Pseudo, tmpfs, overlay, and network filesystems are excluded because they have no block-device source.
- MX-41: Each block device yields one mount entry, keyed by the first mount point in `/proc/self/mountinfo` order.
- MX-42: Mount-point paths are exposed as the user-facing identity of a mount, because the worker and its decks belong to the same owner.

## Sampling and timestamps

| Constant | Meaning | Value |
|---|---|---|
| `MX_INTERVAL` | Time between two sampling ticks | 5000 ms |
| `MX_HISTORY_TICKS` | Retention window in ticks | 720 (1 h) |
| `MX_STALE_TICKS` | Ticks without a newer reading before a reading is stale | 3 (15 s) |

- MX-8: Tick `k` of a history starts at `started_at + k × MX_INTERVAL`.
- MX-9: `started_at` is the worker wall-clock time in Unix milliseconds when the history begins.
- MX-10: Tick times follow a worker monotonic clock that advances during system suspend, so wall-clock steps never reorder samples.
- MX-11: The timestamp of the sample of tick `k` is the start time of tick `k`.
- MX-12: The worker takes at most one sample per tick.
- MX-13: A sample not complete before the next tick starts is discarded, and its tick counts as missed.
- MX-14: Sampling runs whether or not any deck subscribes.
- MX-15: Sampling never blocks other worker work.

## Missing readings and partial samples

- MX-16: A metric that cannot be read is marked missing in its sample, never zero.
- MX-17: A sample with at least one missing metric or value is partial.
- MX-18: A missed tick appends no sample.
- MX-19: A disk reading not complete before the next tick is missing.
- MX-20: When the CPU count or mount count exceeds its bound, the sample keeps the first entries in bound and sets its truncation flag.

## Retention and gaps

- MX-21: History lives in worker memory only and is never written to disk.
- MX-22: The history keeps only samples whose tick is greater than the latest tick minus `MX_HISTORY_TICKS`.
- MX-23: A `latticed` or machine restart starts an empty history with a new `started_at`.
- MX-24: A consumer treats every tick before `started_at` inside its 1 h window as a gap.
- MX-25: A consumer treats every tick between two consecutive samples as a gap.
- MX-26: A consumer treats a missing metric or value in a sample as a gap for that metric only.
- MX-27: A consumer never interpolates across a gap and never draws a gap as zero.

## Staleness

- MX-28: The latest reading of a metric value supersedes every older reading of it.
- MX-29: A latest reading is stale once its age reaches `MX_STALE_TICKS × MX_INTERVAL`, and current before that.
- MX-30: A consumer measures age as the tick distance to its latest applied sample plus its own monotonic time since applying that sample.
- MX-31: A metric value with no reading in the retained history is missing rather than stale.

## Stream

- MX-32: Every Linux worker owns exactly one metrics stream named `/metrics`.
- MX-33: The worker host is the sole writer, and deck writes do not exist.
- MX-34: `hello` for `/metrics` carries `schema_version` 1 per [../core/04-sync-state.md](../core/04-sync-state.md).
- MX-35: The stream incarnation is memory-only, so a worker restart allocates a fresh incarnation per [../core/04-sync-resume.md](../core/04-sync-resume.md).
- MX-36: Each sample commits as one delta batch holding one domain patch per [16-metrics-encoding.md](16-metrics-encoding.md).
- MX-37: Resume, snapshot, and journal bounds follow [../core/04-sync-resume.md](../core/04-sync-resume.md).
- MX-38: The current value of a metric is its latest reading in the history; no separate current-value node exists.

## Platforms

| Worker platform | Metrics |
|---|---|
| Linux | Available |
| Any other | Unavailable |

- MX-43: A non-Linux worker does not offer the `/metrics` stream.
- MX-44: A non-Linux worker neither samples nor retains metrics.

## Open questions

- TBD: which app-facing interface exposes `/metrics` to app code, given WR-20 of [15-wasm-runtime.md](15-wasm-runtime.md)?
- TBD: does a cgroup-limited worker report host values or cgroup-limit values for CPU and memory?
