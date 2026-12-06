# 01 — Pairing and connectivity

Status: draft
Owns: pairing surfaces, pairing feedback copy, connectivity presentation, input-loss notices, and recovery actions.

Abstract: this spec defines what the user sees and does when pairing a worker or watching connectivity degrade. Pairing trust, protocol errors, transport states, retry timing, stream recovery, and relay bootstrap sit outside this file. This file defines screens, controls, copy, visual presentation, and notice behavior only.

```mermaid
sequenceDiagram
    user->>worker: lattice pair
    worker->>user: connect info
    user->>deck: paste connect info
    deck->>user: pairing progress
    deck->>worker: pairing exchange
    worker->>deck: pairing exchange
    deck->>user: paired worker or failure copy
```
| Surface | User must see or do |
|---|---|
| Add worker | Paste connect info, start pairing, and see progress and result |
| Worker rail and status bar | Link label, shape, hue, path, and RTT when available |
| Worker panel | Asleep copy and `Wake` when the platform reports asleep |
| Pane | Input-loss notice above the input control |

- PC-1: The pairing flow asks only for pasted connect info.

## Contract boundary

- PC-2: Pairing trust facts come from [../core/06-system-model.md](../core/06-system-model.md#pairing-in-essence).
- PC-3: Pairing error codes belong to the planned core pairing spec.
- PC-4: Connection and path semantics come from [../core/01-connectivity.md](../core/01-connectivity.md) and [../core/02-reliable.md](../core/02-reliable.md).
- PC-5: Session lifecycle facts come from [../core/06-system-model.md](../core/06-system-model.md#a-sessions-lifecycle).
- PC-6: Stream recovery comes from [../core/04-sync-protocol.md](../core/04-sync-protocol.md).
- PC-7: Confirmed-state rendering comes from [../core/05-ui-model.md](../core/05-ui-model.md).
- PC-8: Relay bootstrap behavior and copy live in [../operations/install-update.md](../operations/01-install-update.md#relay-bootstrap).
- PC-9: Chrome-level sync copy lives in [navigation-shell.md](00-navigation-shell.md).

## Add worker — desktop

`+` on the worker rail opens the `Add worker` popup.

| Part | Presentation |
|---|---|
| Header | `Add worker` and a close control |
| Lead | `Paste the connect info from lattice pair on the worker:` |
| Field | Paste field for connect info |
| Action | `Add` |

- PC-10: The close control and `esc` hide the popup.
- PC-11: Hiding the popup never cancels in-flight pairing.
- PC-12: Successful pairing activates the worker in the deck.

## Add worker — mobile

- PC-13: Mobile opens `Add worker` from the sessions drawer.
- PC-14: The mobile flow contains a header, lead, field, action, and status line.
- PC-15: A sheet presentation uses `r/12`, `sp/4` gutters, and a full-width `Add` control.

## Pairing feedback

| UI phase | User sees | User can |
|---|---|---|
| editing | Paste field and `Add` | Paste, edit, and press `Add` |
| in progress | `pairing with worker…` | Close the surface |
| success | `paired · <worker name>` | Continue to the worker |
| failure | `failed · <error code>` | Edit the field and press `Add` |

## Link presentation

Core owns the semantics of `connecting`, `up`, `stalled`, and `lost`. This section owns labels, shapes, status-bar copy, and hue-token assignment. Token values live in [../../design-system/tokens.json](../../design-system/tokens.json).

| Core state and path | Rail label | Shape | Hue token |
|---|---|---|---|
| `connecting` | `connecting` | bar | `status/wait` |
| `up`, direct | `connected` | filled dot | `status/live` |
| `up`, relay | `connected` | hollow ring | `status/live` |
| `stalled` | `stalled` | bar | `status/wait` |
| `lost` | `offline` | error square | `status/alert` |

| Presentation case | Status-bar copy |
|---|---|
| `connecting` | `<worker> · connecting` |
| `up` | `<worker> · direct · <rtt>ms` or `<worker> · relay · <rtt>ms` |
| `stalled` | `<worker> · stalled · <path>` |
| `lost` | `<worker> · reconnecting · <error code>` |

- PC-16: A relay path appends ` · via <relay host>` to the status-bar copy. PC-17: A stalled link shows no RTT.

## Asleep worker

- PC-18: A platform-reported asleep worker uses the hollow dim ring from `offline` and the label `asleep`.
- PC-19: The worker panel shows `Asleep. Sessions restore when it wakes.`
- PC-20: The worker panel offers `Wake`.

## Input-loss notices

The platform owns delivery, queueing, and refusal outcomes. This section owns notice placement, copy, and dismissal.

| Platform report | Notice copy | Action |
|---|---|---|
| In-flight input report | `stalled · <n> inputs in flight · arrives in order when the link recovers` | None |
| Input-loss report | `link lost · <n> inputs not delivered · not resent` | `Dismiss` |
| Input-refusal report | `<error code> · <n> inputs not delivered · not resent` | `Dismiss` |

- PC-21: The notice renders inside the pane above its input control.
- PC-22: The notice never enters terminal output.
- PC-23: The notice joins the last three input labels with ` · `.
- PC-24: Additional inputs add ` · …` after the third label.
- PC-25: Input labels come from [keyboard.md](07-keyboard.md#input-loss-labels).
- PC-26: A not-delivered notice remains across reconnect until `Dismiss`. PC-27: Closing the instance discards its notice state.

## Open questions

- TBD: What are the mobile pairing container and lead copy, failure surface after popup dismissal, failure recovery copy, and duplicate-worker behavior?
- TBD: What are the worker rename flow, exact selected-worker status wording, `Wake` mechanism, and `Wake` feedback?
- TBD: How are terminal keystrokes grouped as input items in loss notices?
