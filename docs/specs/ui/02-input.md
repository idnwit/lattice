# 02 — Input

Status: draft
Owns: the canonical chrome chord map, platform key mapping, chord conflict resolution, input-loss label format, and the system-level focus chain.

Abstract: input enters through one canonical chord contract with platform-specific mapping. This file owns the chrome chords only — workspace navigation, pane manipulation, the command palette, region switching — plus conflict resolution, input-loss labels, and the focus chain. What input does inside a pane is the typed-event contract of [../app_sdk/02-input-events.md](../app_sdk/02-input-events.md).

## Principles

| Principle | Contract |
|---|---|
| Canonical chords | Every chrome action has one semantic chord entry |
| Platform mapping | Platform differences map explicitly, never implicitly |
| Focus-aware | Chords resolve by focused region and pane state |
| Discoverable | Every chord has a visible UI path |
| Input loss | Destructive chord behavior is labeled when input is at risk |

## Chrome chord map

Workspace navigation and region switching:

| Chord | Action |
|---|---|
| `⌘K` | Command palette |
| `⌘1–9` | Select workspace slot |
| `⌘B` | Toggle sidebar region |
| `⌘,` | Settings |
| `⌘T` | New tab |
| `⌘⇧O` | Open the active tab in a new window, or bring it back, per [14-windows.md](14-windows.md) |
| `⌘⇧T` | New session |

Pane manipulation:

| Chord | Action |
|---|---|
| `⌘D` | Split right |
| `⌘⇧D` | Split down |
| `⌥←` `⌥→` | Move pane focus |
| `⌘W` | Close pane |
| `⌘⇧W` | Force kill focused tab (requires confirmation per [01-workspace.md](01-workspace.md)) |
| `⌘⇧↵` | Zoom pane |
| `esc` | Restore split in zoom |

- IN-1: This table is the complete set of chrome chords; no other file defines system-level chords.

## Platform mapping

- IN-2: Chords are written with macOS glyphs.
- IN-3: On Linux and Windows, chrome chords default to Super with the fallback defaults of [11-shortcuts.md](11-shortcuts.md), which the user can change per action on the deck.
- IN-24: Visible chord labels name the binding that works on the running platform: macOS glyphs on macOS, and the configured fallback written as `Ctrl+Shift+K` elsewhere.
- IN-20: Bare Ctrl combinations pass to the focused terminal, unless the user bound one per [11-shortcuts.md](11-shortcuts.md).
- IN-26: The default fallback takes `Ctrl+Shift+2` and `Ctrl+Shift+6` as workspace slot chords, so a focused terminal receives NUL from `Ctrl+2` and 0x1E from `Ctrl+6`.
- IN-4: The mobile extra-key row contains `esc tab ctrl alt ← ↑ ↓ →`.
- IN-5: The mobile `ctrl` key latches for one keystroke.
- IN-6: Voice input uses hold to talk, release to stop, and slide up to lock.

## Chord conflict resolution

The ownership boundary:

- IN-7: The system owns the chrome chord map in this file; no app may redefine it.
- IN-8: v1 defines no app-declared chord mechanism.
- IN-9: A chord press matching a system chord never reaches the pane as input.
- IN-10: Every non-chord key follows the focus chain unchanged.

- IN-25: A visible control whose action is not implemented renders disabled, says so in its accessible label, and shows no chord label.

## Input-loss labels

Link notices name inputs by chord or action.

- IN-11: A key shows its chord, such as `ctrl+c` or `enter`.
- IN-12: An empty submit shows `(empty line)`.
- IN-13: Labels use lowercase key names joined by `+` with no spaces.
- IN-21: A key label joins modifiers in order `ctrl`, `alt`, `shift`, `meta`, then its key token.
- IN-22: Named key tokens are lowercase `KeyName` variant names, and character tokens are ASCII-lowercased scalars.
- IN-23: Paste, mouse, and resize labels are `paste`, `mouse`, and `resize` per [../app_sdk/02-input-events-v1.md](../app_sdk/02-input-events-v1.md).

TBD: what is the exact label for a press event?

## Focus chain

Input resolves downward through exactly one path:

```mermaid
flowchart LR
    key["native key event"] --> chrome["chrome"]
    chrome -->|"no chord; settings active"| settings["settings controls"]
    chrome -->|"no chord; workspace input-active"| pane["focused pane"]
    pane --> node["focused view-tree node"]
```

- IN-14: Chrome of the active window receives every key event first and consumes system chords.
- IN-15: Outside settings, unconsumed input passes to the focused pane only while the workspace is input-active.
- IN-16: Inside the pane, input reaches the focused view-tree node and becomes a typed event per [../app_sdk/02-input-events.md](../app_sdk/02-input-events.md).
- IN-17: Pane focus moves only through explicit user action: click, tap, or focus chord.
- IN-18: While settings is active, unconsumed input goes to settings controls and never to a pane.
- IN-19: On mobile the workspace is input-active only while its region is selected; on desktop it is input-active whenever visible.

## Key bursts

Keys can arrive faster than the deck draws: typing, key repeat, an input tool. A pane key costs no redraw of its own, so the screen keeps updating while keys arrive.

- IN-27: Delivering a pane input only queues its intents ([../app_sdk/02-input-events.md](../app_sdk/02-input-events.md)), and published state is applied between inputs.
- IN-28: A pane input redraws the deck only when it changed what the deck shows.

## Open questions

- TBD: `⌘T` is shown as both new session and new tab — which one is it?
- TBD: should `⌘1–9` slot selection follow rail-press rules?
- TBD: what is the right-panel toggle chord?
- The add-worker dialog chord question is tracked in [09-add-worker.md](09-add-worker.md).
- The create-project dialog chord question is tracked in [07-projects.md](07-projects.md).
