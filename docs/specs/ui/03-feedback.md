# 03 — Feedback

Status: draft
Owns: generic presentation of connection state, chrome sync state, input-loss notices, asleep workers, and empty states.

Abstract: this spec defines how any surface presents connectivity and delivery feedback. It owns presentation patterns only — labels, shapes, hue tokens, copy formats, notice behavior — never product flows or screens. State semantics live in the core specs it references.

## Contract boundary

- FB-1: Connection and path semantics come from [../core/01-connectivity.md](../core/01-connectivity.md); this file never restates them.
- FB-2: Token values live in [../../design-system/tokens.json](../../design-system/tokens.json); this file names tokens only.
- FB-3: Input-loss label formatting comes from [02-input.md](02-input.md#input-loss-labels).

## Connection-state presentation

Core owns the semantics of `connecting`, `up`, `stalled`, and `lost`; this section owns labels, shapes, status-bar copy, and hue-token assignment.

| Core state and path | Label | Shape | Hue token |
|---|---|---|---|
| `connecting` | `connecting` | indeterminate (`TBD: distinct glyph vs stalled bar`) | `status/wait` |
| `up`, direct | `connected` | filled dot | `status/live` |
| `up`, relay | `connected` | hollow ring | `status/live` |
| `stalled` | `stalled` | bar | `status/wait` |
| `lost` | `offline` | error square | `status/alert` |

| Presentation case | Status-bar copy |
|---|---|
| `connecting` | `<peer> · connecting` |
| `up` | `<peer> · direct · <rtt>ms` or `<peer> · relay · <rtt>ms` |
| `stalled` | `<peer> · stalled · <path>` |
| `lost` | `<peer> · reconnecting · <error code>` |

- FB-4: A relay path appends ` · via <relay host>` to the status-bar copy.
- FB-5: A stalled link shows no RTT.
- FB-27: An `up` link whose path or RTT connectivity does not report yet presents as `connecting`.
- FB-6: Every surface showing peer state uses this mapping verbatim — no surface invents its own labels, shapes, or hues.

## Sync indicator

- FB-7: The chrome sync indicator is a status-bar segment of [00-frame.md](00-frame.md) and shows exactly one of `sync · up to date`, `sync · syncing`, or `sync · offline`.
- FB-8: TBD: which core sync states map to each indicator copy?

## Input-loss notices

| Platform report | Notice copy | Action |
|---|---|---|
| In-flight input report | `stalled · <n> inputs in flight · arrives in order when the link recovers` | None |
| Input-loss report | `link lost · <n> inputs not delivered · not resent` | `Dismiss` |
| Input-refusal report | `<error code> · <n> inputs not delivered · not resent` | `Dismiss` |

- FB-9: The notice renders inside the pane above its input control.
- FB-10: The notice never enters terminal output.
- FB-11: The notice joins the last three input labels with ` · `.
- FB-12: Additional inputs add ` · …` after the third label.
- FB-13: A not-delivered notice remains across reconnect until `Dismiss`.
- FB-14: An in-flight notice clears itself when the link recovers; it has no action.
- FB-15: Closing the instance discards its notice state.

## Intent failure notices

A failed app intent reuses the input-refusal report above; this section owns its codes. Intent outcomes follow [../app_sdk/15-wasm-runtime-host.md](../app_sdk/15-wasm-runtime-host.md).

| Intent outcome | `<error code>` |
|---|---|
| `IntentResult::error` | `intent.app_error` |
| Call reset without `IntentResult`, transport failure, or non-canonical answer | `intent.reset` |
| Intent refused at a deck pending-intent bound | `intent.queue_full` |

- FB-24: A failed intent shows the input-refusal notice of its instance with the code of this table.
- FB-25: The notice label of a failed intent is its `<action>` segment.
- FB-26: A failed intent changes no shown app content, because shown content always comes from the confirmed replica.

## Asleep or unreachable worker

- FB-16: A platform-reported asleep worker uses the `offline` state-token glyph, a hollow dim ring, and the label `asleep`.
- FB-23: The `offline` label of a `lost` link keeps its error square; only the asleep presentation uses the dim ring.
- FB-17: The asleep presentation carries the panel copy `Asleep. Sessions restore when it wakes.`
- FB-18: The asleep presentation offers a `Wake` action.
- FB-19: State is shape plus hue, never hue alone.

## Empty states

- FB-20: Every region and surface defines an empty state.
- FB-21: An empty state states the condition once in plain copy and offers at most one recovery action.
- FB-22: Empty states reuse the standard presentation tokens; no surface invents a bespoke empty look.

## Open questions

- TBD: What is the asleep status-bar copy? Interim: `<peer> · asleep`.
- TBD: What are the exact `<error code>` renderings in status-bar and refusal-notice copy?
- TBD: What is the `Wake` mechanism and its feedback presentation?
- TBD: How are keystrokes grouped into the `<n>` count of loss notices?
