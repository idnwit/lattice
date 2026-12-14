# 09 — Add worker

Status: draft
Owns: the add-worker surface — its entry points, the paste dialog, the result surface, and the presentation of live application.

Abstract: adding a worker pins its peer payload on the deck, and the deck applies the pin to its running node without a restart. The payload format, validation, error classes, and application semantics live in [../core/07-pairing.md](../core/07-pairing.md) and are never restated here. This spec owns only what the user sees and does. Exact copy is undecided except where noted.

```mermaid
sequenceDiagram
    participant user
    participant deck
    participant worker
    user->>worker: run lattice pair
    worker-->>user: payload text
    user->>deck: paste payload, submit
    deck->>deck: validate, write pin atomically, apply live
    deck->>worker: dial per connectivity
    user->>worker: pin the deck through the CLI
```

## Entry points

- AW-1: A deck with no pinned workers shows a first-run empty state per [03-feedback.md](03-feedback.md) whose one recovery action opens the add-worker dialog.
- AW-2: The worker rail carries a `+` entry that opens the same dialog.
- AW-3: Both entries open the identical centered dialog.
- AW-4: Once one worker is pinned, the first-run empty state never returns and the rail `+` remains the only entry.
- TBD: what is the first-run empty-state copy?

## Paste dialog

- AW-5: The dialog accepts the pasted payload text of [../core/07-pairing.md](../core/07-pairing.md).
- AW-6: Validation uses the error classes of [../core/07-pairing.md](../core/07-pairing.md) and nothing else.
- AW-7: Submitting a valid payload pins the worker and opens the result surface.
- AW-8: Submitting an invalid payload pins nothing and keeps the dialog open.
- TBD: how are validation errors presented — one at a time or several, and with what copy?
- TBD: what is the exact dialog copy, including title, hint, and submit label?

## Result surface

- AW-9: The deck never restarts after adding a worker, because the pin applies to the live node per [../core/07-pairing.md](../core/07-pairing.md).
- AW-10: The result surface shows the worker as pinned and the deck as connecting.
- AW-11: Connection presentation after the add follows [03-feedback.md](03-feedback.md).
- AW-12: The result surface presents the deck's own payload for pinning on the worker, because the worker must pin the deck per the pinning rules of [../core/06-system-model.md](../core/06-system-model.md).
- AW-13: The result surface states that worker-side pinning uses the CLI and may require a worker restart per [../core/07-pairing.md](../core/07-pairing.md).
- AW-14: The deck payload presentation offers a copy action.
- AW-15: A valid payload for an already pinned peer updates that pin and applies the replacement live.
- AW-16: A failed atomic pin write changes nothing, and the surface presents the stable config error class.
- AW-17: When PAIR-51 rejects a valid payload after its atomic write, the dialog stays open with the live-pin rejection code and no worker is added to the rail.
- AW-18: When the restoring write of PAIR-54 fails, the dialog stays open with `config.io`.
- TBD: what is the exact result-surface copy?

## Waiting state

- AW-19: A submission in flight puts the dialog in the waiting state.
- AW-20: The waiting state disables the submit action and refuses further submissions.
- AW-21: Reopening resets any error but keeps the waiting state while a submission is in flight, including one started before closing.

## Keyboard and focus

- AW-22: Every add-worker control is focusable and activates from the keyboard.
- AW-23: Opening the add-worker surface moves keyboard focus into it.
- AW-24: Tab and Shift-Tab keep keyboard focus inside the open surface.
- AW-25: Closing the surface restores the focus it replaced.

## Open questions

- TBD: what does the surface show when dialing the new worker fails, and what is its copy?
- TBD: what does the add-worker surface show when the deck config is missing or unreadable?
- TBD: is there a chrome chord for opening the add-worker dialog?
- TBD: how does the result surface present copy pending, done, and failure?
