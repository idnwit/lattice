# 01 — Pairing and connectivity

Status: draft
Owns: pairing surfaces, pairing feedback copy, connectivity presentation, input-loss notices, and recovery actions.

Abstract: this spec defines what the user sees and does when pairing a worker or watching connectivity degrade. Pairing trust, protocol errors, transport states, retry timing, stream recovery, and relay bootstrap sit outside this file. This file defines screens, controls, copy, visual presentation, and notice behavior only.
```mermaid
sequenceDiagram
    user->>deck: start pairing
    deck->>user: pair command carrying the deck's public key
    user->>worker: run the command in the lattice shell CLI
    worker->>user: connect info {worker public key, chains}
    user->>deck: paste connect info
    deck->>user: pairing progress
    deck->>user: paired worker or failure copy
```
| Surface | User must see or do |
|---|---|
| Add worker | Copy the pair command, paste connect info, start pairing, and see progress and result |
| Worker rail and status bar | Link label, shape, hue, path, and RTT when available |
| Worker panel | Asleep copy and `Wake` when the platform reports asleep |
| Pane | Input-loss notice above the input control |

- PC-1: Pairing is two manual copies: the pair command from deck to worker, then the connect info from worker to deck.

## Contract boundary

- PC-2: Pairing trust facts and the canonical flow come from [../core/06-system-model.md](../core/06-system-model.md#pairing-in-essence); this file owns presentation only.
- PC-3: Connection and path semantics come from [../core/01-connectivity.md](../core/01-connectivity.md) and [../core/02-reliable.md](../core/02-reliable.md).
- PC-3: Session lifecycle facts come from [../core/06-system-model.md](../core/06-system-model.md#a-sessions-lifecycle).
- PC-3: Stream recovery comes from [../core/04-sync-protocol.md](../core/04-sync-protocol.md).
- PC-3: Confirmed-state rendering comes from [../core/05-ui-model.md](../core/05-ui-model.md).
- PC-3: Relay bootstrap behavior and copy live in [../operations/install-update.md](../operations/01-install-update.md#relay-bootstrap).
- PC-3: Chrome-level sync copy lives in [navigation-shell.md](00-navigation-shell.md).

## Add worker — desktop

`+` on the worker rail opens the `Add worker` popup. The popup presents two steps in order: copy the command, then paste the result.

| Part | Presentation |
|---|---|
| Header | `Add worker` and a close control |
| Step 1 | The pair command carrying the deck's public key, with a copy control |
| Step 2 | Paste field for the connect info the worker prints |
| Action | `Add` |

- PC-10: The close control and `esc` hide the popup.
- PC-11: Hiding the popup never cancels in-flight pairing.
- PC-12: Successful pairing activates the worker in the deck.
- PC-13: The copy control copies the full command in one action.
- PC-14: Public keys are not secrets; the surface never warns about exposure.

## Add worker — mobile

- PC-15: Mobile opens `Add worker` from the sessions drawer.
- PC-16: The mobile flow contains a header, the command step with copy control, the paste field, action, and status line.
- PC-17: A sheet presentation uses `r/12`, `sp/4` gutters, and a full-width `Add` control.

## Pairing feedback

| UI phase | User sees | User can |
|---|---|---|
| editing | Pair command with copy control, paste field, and `Add` | Copy the command, paste, edit, and press `Add` |
| in progress | `pairing with worker…` | Close the surface |
| success | `paired · <worker name>` | Continue to the worker |
| failure | Failure copy per cause | Edit the field and press `Add` |

| Failure point | Where it surfaces | Copy |
|---|---|---|
| Pair command invalid or key format unrecognized | Worker CLI output; no connect info prints | TBD: what does the CLI print? |
| Connect info unparsable | Paste surface, inline | TBD: what copy marks an unparsable paste? |
| Peer unreachable after paste | Pairing surface | TBD: what copy marks an unreachable peer? |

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

- PC-18: A relay path appends ` · via <relay host>` to the status-bar copy. PC-19: A stalled link shows no RTT.

## Asleep worker

- PC-20: A platform-reported asleep worker uses the hollow dim ring from `offline` and the label `asleep`. PC-21: The worker panel shows `Asleep. Sessions restore when it wakes.`
- PC-22: The worker panel offers `Wake`.

## Input-loss notices

The platform owns delivery, queueing, and refusal outcomes. This section owns notice placement, copy, and dismissal.

| Platform report | Notice copy | Action |
|---|---|---|
| In-flight input report | `stalled · <n> inputs in flight · arrives in order when the link recovers` | None |
| Input-loss report | `link lost · <n> inputs not delivered · not resent` | `Dismiss` |
| Input-refusal report | `<error code> · <n> inputs not delivered · not resent` | `Dismiss` |

- PC-23: The notice renders inside the pane above its input control.
- PC-24: The notice never enters terminal output.
- PC-25: The notice joins the last three input labels with ` · `.
- PC-26: Additional inputs add ` · …` after the third label.
- PC-27: Input labels come from [keyboard.md](07-keyboard.md#input-loss-labels).
- PC-28: A not-delivered notice remains across reconnect until `Dismiss`. PC-29: Closing the instance discards its notice state.

## Open questions

- TBD: What are the exact pair-command syntax, step lead copy, mobile pairing container, failure surface after popup dismissal, failure recovery copy, and duplicate-worker behavior?
- TBD: What are the worker rename flow, exact selected-worker status wording, `Wake` mechanism, `Wake` feedback, and keystroke grouping in loss notices?
