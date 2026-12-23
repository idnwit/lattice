# 09 — Add worker

Status: draft
Owns: the add-worker surface — its entry points, its dialog, and the presentation of a pairing in progress.

Abstract: the user runs one command on the worker, pastes what it prints into the deck, and presses `Connect`. Both sides then wait for each other, and on success the dialog and the command close by themselves. The payload, its validation, and the pairing rules live in [../core/07-pairing.md](../core/07-pairing.md) and [../core/07-pairing-invite.md](../core/07-pairing-invite.md) and are never restated here.

```mermaid
flowchart LR
    paste["paste"] -->|Connect| connecting
    connecting -->|connected| closed["dialog closes, worker selected"]
    connecting -->|failed or timed out| failed["error, Connect again"]
    failed -->|Connect| connecting
```

## Entry points

- AW-1: A deck with no pinned workers shows a first-run empty state per [03-feedback.md](03-feedback.md) whose one recovery action opens the add-worker dialog.
- AW-2: The worker rail carries a `+` entry that opens the same dialog.
- AW-3: Both entries open the identical centered dialog.
- AW-4: Once one worker is pinned, the first-run empty state never returns and the rail `+` remains the only entry.
- TBD: what is the first-run empty-state copy?

## Dialog

The dialog shows its steps from top to bottom: run the command on the worker, then paste its output here.

- AW-5: Step 1 shows the command `lattice pair` with a copy action, as the installer places it on a worker.
- AW-6: Step 2 is the field for the pair info of [../core/07-pairing.md](../core/07-pairing.md), and its action is `Connect`.
- AW-7: `Connect` validates the pair info and connects to the worker (PAIR-51).
- AW-8: Invalid pair info connects nothing and keeps the dialog open with the error class.
- AW-9: The deck never shows its own pair info, because the worker learns the deck from the connection.
- AW-28: Pasting replaces the whole content of the field.
- TBD: what readable copy goes with each error class?

## Connecting

- AW-10: While connecting, the dialog shows the worker's name and the seconds that are left.
- AW-19: The connecting state disables the field and `Connect`, and refuses further submissions.
- AW-12: Closing the dialog while connecting stops the attempt, and the worker is forgotten.
- AW-13: On success the dialog closes by itself, the new worker is selected, and a notice says that it is paired, per [03-feedback.md](03-feedback.md).
- AW-14: A worker enters the rail only on success.
- AW-15: Pair info of an already paired worker updates it on success and changes nothing on failure.
- AW-16: On a failure or timeout the dialog stays open with the error and the pasted text, and `Connect` tries again.
- AW-17: The timeout copy tells the user to check that `lattice pair` still waits on the worker.

## Keyboard and focus

- AW-22: Every add-worker control is focusable and activates from the keyboard.
- AW-23: Opening the add-worker surface moves keyboard focus into it.
- AW-24: Tab and Shift-Tab keep keyboard focus inside the open surface.
- AW-25: Closing the surface restores the focus it replaced.

## Open questions

- TBD: what does the add-worker surface show when the deck config is missing or unreadable?
- TBD: is there a chrome chord for opening the add-worker dialog?
