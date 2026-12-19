# App: worker stats

Status: draft
Owns: the design and implementation contract of the built-in worker stats app.

Abstract: worker stats shows the current host metrics of one worker and their last hour. It is a built-in `worker`-mode singleton on `lattice:app@1.4.0` that runs automatically alongside every Linux worker. Its runner collects host `/proc` metrics on a `5000` ms `tick` and commits `metrics_history` state defined in [../app_sdk/16-metrics.md](../app_sdk/16-metrics.md). Gaps, stale readings, and missing readings stay visible; the app never fills them.

```mermaid
flowchart LR
    sampler["worker sampler"] --> metrics["/metrics stream"]
    metrics -- "sync" --> viewer["stats viewer on deck"]
    rail["worker entry in the rail"] -- "attach intent" --> inst["worker-mode singleton"]
    inst --> viewer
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
- WSTAT-2: The user opens stats from that worker's entry in the worker rail.
- WSTAT-3: Opening attaches to the worker singleton per IM-18 and never creates a second instance.
- WSTAT-4: Opening places the singleton main surface per IM-39.
- WSTAT-5: Closing the placement leaves the instance running per IM-22.
- WSTAT-6: Each worker has its own stats view, and no view combines workers.

## Data

- WSTAT-7: The runner uses `timer` (`tick_interval_ms = 5000`) and global read-only `fs` (`/proc/stat`, `/proc/meminfo`, `/proc/loadavg`) to collect host values per MX-48.
- WSTAT-8: The runner commits `metrics_history` state using the encoding of [../app_sdk/16-metrics-encoding.md](../app_sdk/16-metrics-encoding.md) (reusing `crates/app-sdk/metrics`).
- WSTAT-9: The app declares no process, net, write `fs`, app-state, ports, settings, or effects capabilities.
- WSTAT-10: The app sends no intents in v1.
- WSTAT-19: Disk mounts via `statvfs` remain a follow-up until `fs::statvfs` lands; mount truncation sets `disks_truncated` and skips new mounts past `MX_MAX_MOUNTS` per MX-49.
- WSTAT-20: The deck reads the latest `cpu` and `mem` share from confirmed `dev.lattice.stats` state to populate the `worker_card()` progress meters.

## Viewer

The viewer shows every metric of [../app_sdk/16-metrics.md](../app_sdk/16-metrics.md) and nothing else.

| Metric | Current value | 1 h history |
|---|---|---|
| CPU | Busy share per logical CPU | Busy share per logical CPU |
| Memory | `used`, `available`, `total` | `used` against `total` |
| Swap | `used`, `total` | `used` against `total` |
| Disk | `used`, `total` per mount | `used` against `total` per mount |
| Load | `one`, `five`, `fifteen` | `one`, `five`, `fifteen` |

- WSTAT-11: The history axis spans the 1 h window ending at the latest applied sample.
- WSTAT-12: Each metric draws gaps per MX-30 to MX-33 of [../app_sdk/16-metrics.md](../app_sdk/16-metrics.md).
- WSTAT-13: A restart gap and a missed-tick gap use the same gap presentation.
- WSTAT-14: Chart form, layout, and scaling are implementation-time presentation detail.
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
| missing | No reading in retained history per MX-38 | No number and no chart mark | TBD |
| stale | Latest reading stale per MX-35 | TBD: which shape-plus-hue treatment marks a stale value, pending the design canvas? | TBD |
| offline | Worker link not `up` | Platform pane treatment for the link state | Platform link label |
| failed | Viewer `load` or `render` failure | Failed placeholder per WR-49 of [../app_sdk/15-wasm-runtime.md](../app_sdk/15-wasm-runtime.md) | Platform failed label |
| unsupported | Worker does not offer `/metrics` per MX-46 | Platform empty-state pattern, no recovery action | TBD |

- WSTAT-15: A missing value never renders as zero.
- WSTAT-16: The stale state applies per metric value, so one stale value never marks the others stale.
- WSTAT-17: While offline, values keep their own stale or current state under MX-37.
- WSTAT-18: On a non-Linux worker the viewer shows the unsupported state instead of any metric.

## Open questions

- Option A alignment: the platform-owned Worker card at the top of the worker panel (`docs/design-system/components.md`, `docs/specs/ui/00-frame.md`) owns the compact `cpu` / `mem` / OS summary, while `dev.lattice.stats` provides the detailed worker-mode telemetry view (`@ext/workerpanel` remains optional).
