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
| `⌘T` | New tab — conflict pending, see Open questions |

Pane manipulation:

| Chord | Action |
|---|---|
| `⌘D` | Split right |
| `⌘⇧D` | Split down |
| `⌥←` `⌥→` | Move pane focus |
| `⌘W` | Close pane |
| `⌘⇧W` | Force kill focused tab |
| `⌘⇧↵` | Zoom pane |
| `esc` | Restore split in zoom |

- IN-1: This table is the complete set of chrome chords; no other file defines system-level chords.

## Platform mapping

- IN-2: Chords are written with macOS glyphs.
- IN-3: On Linux and Windows, `⌘` maps to `Ctrl`.
- IN-4: The mobile extra-key row contains `esc tab ctrl alt ← ↑ ↓ →`.
- IN-5: The mobile `ctrl` key latches for one keystroke.
- IN-6: Voice input uses hold to talk, release to stop, and slide up to lock.

## Chord conflict resolution

The ownership boundary:

- IN-7: The system owns the chrome chord map in this file; no app may redefine it.
- IN-8: Apps declare their own chords through the extension mechanism, scoped to the focused pane.
- IN-9: A system chord always wins over an app-declared chord at the same key combination.
- IN-10: An app chord fires only while its pane holds focus; it never fires from another pane.
- IN-11: A conflict between two app-declared chords within one focused pane is a declaration error and surfaces at load time, not at runtime.
- IN-12: A chord press matching a system chord never reaches the pane as input.
- IN-13: Detection of a system-versus-app conflict occurs when the app declares its chords, and the system chord wins silently.

TBD: whether an app may shadow a system chord while its pane is zoomed or fullscreen.

## Input-loss labels

Link notices name inputs by chord or action.

- IN-14: A key shows its chord, such as `ctrl+c` or `enter`.
- IN-15: An empty submit shows `(empty line)`.
- IN-16: Labels use lowercase key names joined by `+` with no spaces.

TBD: what are the exact labels for keys and press events?

## Focus chain

Input resolves downward through exactly one path:

```mermaid
flowchart LR
    key["native key event"] --> chrome["chrome"]
    chrome -->|"no system chord match"| pane["focused pane"]
    pane --> node["focused view-tree node"]
```

- IN-17: Chrome receives every key event first and consumes system chords.
- IN-18: Unconsumed input passes to the focused pane, never to any other pane.
- IN-19: Inside the pane, input reaches the focused view-tree node and becomes a typed event per [../app_sdk/02-input-events.md](../app_sdk/02-input-events.md).
- IN-20: Focus moves only through explicit user action: click, tap, or focus chord.

## Open questions

- TBD: `⌘T` is shown as both new session and new tab — which one is it?
- TBD: should `⌘1–9` slot selection follow rail-press rules?
- TBD: is the `⌘` to `Ctrl` mapping confirmed, and does it conflict with terminal control keys?
- TBD: what is the right-panel toggle chord?
- TBD: may an app shadow a system chord while zoomed or fullscreen?
