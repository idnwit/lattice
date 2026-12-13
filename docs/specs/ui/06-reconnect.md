# 06 — Reconnect

Status: draft
Owns: how a deck retries a lost worker link and rebuilds its per-connection worker binding.

Abstract: a deck holds one worker binding per worker connection: its replicas, viewer attachments, and intent queues. When the connection drops, the binding dies with it, because channels never outlive their connection. This spec owns the deck's connect retry schedule and the rebuild order on the next connection. Presentation during and after the outage is owned by [03-feedback.md](03-feedback.md) and [01-workspace.md](01-workspace.md#reattach-after-reconnect).

```mermaid
stateDiagram-v2
    [*] --> connecting
    connecting --> rebuilding: connection up
    connecting --> waiting: connect fails
    waiting --> connecting: backoff delay elapsed
    rebuilding --> bound: binding rebuilt
    bound --> waiting: connection lost
```

## Retry schedule

- RC-1: The reliable layer re-dials a dropped connection per RL-15 of [../core/02-reliable.md](../core/02-reliable.md), and the deck adds no parallel dialer.
- RC-2: When a deck connect attempt fails, the deck waits the current backoff delay before its next attempt.
- RC-3: The first delay is `RECONNECT_BACKOFF_MIN`.
- RC-4: Each further failure doubles the delay, capped at `RECONNECT_BACKOFF_MAX`.
- RC-5: A connection that comes up resets the delay to `RECONNECT_BACKOFF_MIN`.
- RC-6: `RECONNECT_BACKOFF_MIN` is at least `REDIAL_INTERVAL` of [../core/02-reliable.md](../core/02-reliable.md), so the deck never retries faster than the transport.
- RC-7: The deck retries without limit while the worker stays paired.

| Constant | Meaning | Value | Justification |
|---|---|---|---|
| `RECONNECT_BACKOFF_MIN` | first and reset retry delay | 1 s | equals the transport `REDIAL_INTERVAL` floor of RC-6 |
| `RECONNECT_BACKOFF_MAX` | largest retry delay | 8 s | a restarted relay or `latticed` is found within 8 s plus one handshake |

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
- RC-12: A rebuild step that fails on a live connection resets that connection, and the retry schedule applies.

## Presentation

- RC-13: Connection state during the outage presents per the connection-state table of [03-feedback.md](03-feedback.md).
- RC-14: Intents lost with the old connection present per FB-13 and FB-14 of [03-feedback.md](03-feedback.md).
- RC-15: Placements restore per WS-22 to WS-26 of [01-workspace.md](01-workspace.md).

## Open questions

- TBD: does the deck show the current backoff delay or a manual `Retry now` action while `lost`?
- TBD: does a deck stop retrying a worker that stays unreachable for a long time, and how is that shown?
