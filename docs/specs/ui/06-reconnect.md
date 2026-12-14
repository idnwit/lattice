# 06 — Reconnect

Status: draft
Owns: how a deck rebuilds its per-connection worker binding when a worker connection comes up again.

Abstract: a deck holds one worker binding per worker connection: its replicas, viewer attachments, and intent queues. When the connection drops, the binding dies with it, because channels never outlive their connection. Re-dialing is owned by the reliable layer; this spec owns only the rebuild order on the next connection and its state mapping. Presentation during and after the outage is owned by [03-feedback.md](03-feedback.md) and [01-workspace.md](01-workspace.md#reattach-after-reconnect).

```mermaid
stateDiagram-v2
    [*] --> connecting
    connecting --> rebuilding: connection up
    connecting --> lost: dial fails Unreachable
    rebuilding --> bound: binding rebuilt
    bound --> lost: connection lost
    rebuilding --> lost: connection lost
    lost --> rebuilding: RL-15 re-dial succeeds
```

## Re-dial and state mapping

- RC-1: The reliable layer re-dials a dropped connection per RL-15 of [../core/02-reliable.md](../core/02-reliable.md), and the deck adds no retry loop, timer, or dialer of its own.
- RC-16: The deck binding state follows its worker connection and the core connection state of [../core/01-connectivity.md](../core/01-connectivity.md) per the table below.

| Binding state | Connection | Core state | Binding |
|---|---|---|---|
| `connecting` | first dial in flight | any | none yet |
| `rebuilding` | open | any | rebuild steps below in progress |
| `bound` | open | any | every rebuild step done |
| `lost` | closed, or first dial failed | any | old binding dropped; waits for RL-15 |

- RC-17: A `stalled` connection keeps its binding, because channels live as long as their connection (RPC-31).
- RC-18: A core `lost` peer keeps its binding while its connection stays open, because RL-14 keeps it alive.
- RC-19: The deck learns of the re-dialed connection by calling `connect`, which waits per RL-27.

## Rebuild on a new connection

Every channel and call of the old connection is gone per RPC-31 of [../core/03-rpc.md](../core/03-rpc.md) and SP-60 of [../core/04-sync-resume.md](../core/04-sync-resume.md).

| Step | Deck action | Contract |
|---|---|---|
| 1 | drop every channel driver and pending call of the old connection | RPC-31 |
| 2 | offer the built-in package inventory | PP-12 of [../app_sdk/12-package-provisioning.md](../app_sdk/12-package-provisioning.md) |
| 3 | open fresh replicas of `/instances`, `/workspace`, and `/projects` | [../app_sdk/11-instance-directory.md](../app_sdk/11-instance-directory.md), [../app_sdk/14-workspace.md](../app_sdk/14-workspace.md), [../app_sdk/14-project.md](../app_sdk/14-project.md) |
| 4 | reattach each placement's instance-state replica | WS-23 of [01-workspace.md](01-workspace.md) |

- RC-8: Each fresh replica sends `hello` with its retained incarnation and watermark, so the worker answers with journal replay or a snapshot per SP-10 of [../core/04-sync-resume.md](../core/04-sync-resume.md).
- RC-9: A worker restart surfaces as a fresh incarnation, so the deck accepts the snapshot and never treats it as corruption (SP-99).
- RC-10: Intents queued on the old connection are never re-sent on the new one, matching the input-loss report of [03-feedback.md](03-feedback.md).
- RC-11: Viewers keep their last confirmed state on screen until the rebuilt replica confirms new state (WS-22).
- RC-12: A rebuild step that fails on a live connection resets that connection, so recovery runs through RL-15.
- RC-22: Any re-subscription of a closed state channel, during the outage or after it, reuses the retained replica unless SP-115 failed it, so viewer input never waits on a fresh snapshot.

## Presentation

- RC-13: Connection state during the outage presents per the connection-state table of [03-feedback.md](03-feedback.md).
- RC-20: While its connection is open, the worker link presents the core state and path.
- RC-21: Without an open connection, the worker link presents `lost` with the reliable error code of the close or the failed dial.
- RC-14: Intents lost with the old connection present per FB-13 and FB-14 of [03-feedback.md](03-feedback.md).
- RC-15: Placements restore per WS-22 to WS-26 of [01-workspace.md](01-workspace.md).

## Open questions

- TBD: does the deck offer a manual `Retry now` action while `lost`?
- TBD: what copy and action does the deck show after a dial fails with an error RL-15 never re-dials, such as `Auth`?
- TBD: what does the deck show when its data directory has no config or an unreadable one? A valid config with no pinned worker shows the first-run empty state of `09-add-worker.md`.
