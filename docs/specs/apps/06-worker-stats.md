# App: worker stats

Status: draft
Owns: the design and implementation contract of the built-in worker stats app.

Abstract: worker stats shows the current host metrics of one worker. It is a built-in `worker`-mode singleton on `lattice:app@1.4.0` that runs automatically alongside every Linux worker. The deck shows its latest state as a compact widget in the worker card. Its runner collects host `/proc` metrics and per-mount disk usage on a `5000` ms `tick` and commits `metrics_history` state defined in [../app_sdk/16-metrics.md](../app_sdk/16-metrics.md). Missing readings stay visible; the app never fills them.

```mermaid
flowchart LR
    sampler["worker sampler"] --> metrics["/metrics stream"]
    metrics -- "sync" --> widget["stats widget in the worker card"]
    metrics -- "sync" --> viewer["stats viewer"]
```

| Item | Value |
|---|---|
| Id | `dev.lattice.stats` |
| Kind | `stats` |
| API | `lattice:app@1.4.0` |
| Instance mode | `worker` per [../app_sdk/00-instance-modes.md](../app_sdk/00-instance-modes.md) |
| Runner | WASM (`tick_interval_ms = 5000`, `timer`, read-only global `fs`) |
| Viewer | WASM |
| Contracts | [../app_sdk/16-metrics.md](../app_sdk/16-metrics.md), [../app_sdk/04-timer.md](../app_sdk/04-timer.md) |
| Platforms | Linux workers; other workers show the unsupported state |

## Activation

- WSTAT-1: The platform reconciles one stats instance per worker per IM-33 and IM-34 of [../app_sdk/00-instance-modes.md](../app_sdk/00-instance-modes.md).
- WSTAT-2: The user reads worker stats in the widget (Widget section); v1 adds no stats-specific entry that opens the viewer.
- WSTAT-3: The deck attaches to the worker singleton per IM-18 to read its state and never creates a second instance.
- WSTAT-4: When a generic platform entry opens the viewer, it places the singleton main surface per IM-39.
- WSTAT-5: Closing the placement leaves the instance running per IM-22.
- WSTAT-6: Each worker has its own stats, and no widget or view combines workers.

## Data

- WSTAT-7: The runner uses `timer` (`tick_interval_ms = 5000`) and global read-only `fs` (`/proc/stat`, `/proc/meminfo`, `/proc/loadavg`, `/proc/self/mountinfo`) plus `statvfs` to collect host values per MX-48 and MX-49.
- WSTAT-8: The runner commits `metrics_history` state using the encoding of [../app_sdk/16-metrics-encoding.md](../app_sdk/16-metrics-encoding.md) (reusing `crates/app-sdk/metrics`).
- WSTAT-9: The app declares no process, net, write `fs`, app-state, ports, settings, or effects capabilities.
- WSTAT-10: The app sends no intents in v1.
- WSTAT-19: The runner collects one disk reading per included mount per MX-49 via `statvfs` per FS-69 of [../app_sdk/04-fs-async.md](../app_sdk/04-fs-async.md); its manifest declares global `statvfs` access on the `/` prefix and read access on `/proc/self/mountinfo`. Mount truncation sets `disks_truncated` and skips new mounts past `MX_MAX_MOUNTS` per MX-49 and MXE-15 of [../app_sdk/16-metrics-encoding.md](../app_sdk/16-metrics-encoding.md).
- WSTAT-20: The deck reads the latest `cpu`, `mem`, and per-mount disk shares from confirmed `dev.lattice.stats` state to populate the widget.

## Widget

The deck draws the widget in the worker card of [../ui/00-frame.md](../ui/00-frame.md). Look and tokens: [../../design-system/components.md](../../design-system/components.md) › Worker stats widget.

| Value | Source |
|---|---|
| CPU | Mean busy share over the logical CPUs that have a reading |
| RAM | `used / total` of `mem` |
| Disk | `used / total` of the `/` mount |

- WSTAT-22: The widget shows CPU, RAM, and disk `/` of the latest sample, each as an icon plus a whole percent.
- WSTAT-23: A value has level `high` from 85% and `critical` from 95%, computed from the percent as shown, so equal numbers always look equal.
- WSTAT-24: Level is hue plus a mark shape, never hue alone.
- WSTAT-25: A value missing from the latest sample shows `—` with no level, even when an older reading exists (narrower than MX-45), including when no `/` mount is reported.
- WSTAT-26: Expanding the widget adds one row per mount in `mounts` order with mount path and whole percent; `disks_truncated` adds one truncated note row.
- WSTAT-27: The expanded state is device-local, starts collapsed, and applies to every worker of that deck.
- WSTAT-28: The collapsed rail shows the same three values and levels without expansion.
- WSTAT-29: While offline, the widget keeps the latest applied values; the link state beside it carries the offline mark.
- TBD: which chord expands the widget?

## Viewer

The viewer shows every metric of [../app_sdk/16-metrics.md](../app_sdk/16-metrics.md) and nothing else.

| Metric | Current value |
|---|---|
| CPU | Busy share per logical CPU |
| Memory | `used`, `available`, `total` |
| Swap | `used`, `total` |
| Disk | `used`, `total` per mount |
| Load | `one`, `five`, `fifteen` |

- WSTAT-11: The viewer shows the latest reading of every metric only; retained history is not charted in v1.
- WSTAT-12: The disk section lists every mount of the latest sample in `mounts` order, up to `MX_MAX_MOUNTS`, with no pagination or silent truncation; `disks_truncated` adds one truncated note row.
- WSTAT-13: The viewer shows one row per mount with mount point, used and total in binary units, and a percent meter.
- WSTAT-14: A mount whose latest reading is missing keeps its row with missing values; it is never omitted and never rendered as zero.
- WSTAT-21: Byte values format in binary units (`KiB`, `MiB`, `GiB`).
- TBD: what label copy names each metric group and field?

## States

State is shape plus hue plus text, never hue alone. Shapes and hues are tokens of [../../design-system/tokens.json](../../design-system/tokens.json).

| State | Condition | Presentation | Copy |
|---|---|---|---|
| loading | No `/metrics` snapshot applied yet | Platform loading presentation | TBD |
| empty | Snapshot applied and `samples` empty | Platform empty state, no recovery action | TBD |
| current | Latest reading current per MX-35 | Value in `fg` | None |
| partial | Latest sample is partial per MX-23 | Missing values per the missing row; other values unchanged | None |
| missing | No reading in retained history per MX-38 | Missing glyph, row stays present | TBD |
| offline | Worker link not `up` | Platform pane treatment for the link state | Platform link label |
| failed | Viewer `load` or `render` failure | Failed placeholder per WR-49 of [../app_sdk/15-wasm-runtime.md](../app_sdk/15-wasm-runtime.md) | Platform failed label |
| unsupported | Worker does not offer `/metrics` per MX-46 | Platform empty-state pattern, no recovery action | TBD |

- WSTAT-15: A missing value never renders as zero.
- WSTAT-16: A missing metric never hides its row: CPU, memory, swap, load, and disk rows stay present with missing values.
- WSTAT-17: While offline, the latest applied values stay visible under the platform pane treatment; v1 marks no stale state.
- WSTAT-18: On a non-Linux worker the viewer shows the unsupported state instead of any metric.

## Open questions

- TBD: does the viewer stay in the package once the widget covers the daily need, or does a generic entry of FR-25 open it?
