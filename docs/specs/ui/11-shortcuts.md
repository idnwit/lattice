# 11 — Shortcuts

Status: draft
Owns: the deck shortcut set, its defaults, editing rules, conflict handling, storage, and the macOS Option key setting.

Abstract: every deck shortcut is one binding from an action to a chord, and the user can change it on that deck. The actions and their meaning come from [02-input.md](02-input.md) and [../apps/01-terminal-viewport.md](../apps/01-terminal-viewport.md). Bindings are local to one deck, apply to all its windows, and never reach a worker.

## Actions and defaults

| Group | Action | macOS | Linux and Windows |
|---|---|---|---|
| Deck | `new_tab` | `⌘T` | `Ctrl+Shift+T` |
| Deck | `force_kill_tab` | `⌘⇧W` | `Ctrl+Alt+Shift+W` |
| Deck | `open_in_new_window` | `⌘⇧O` | `Ctrl+Shift+O` |
| Deck | `toggle_sidebar` | `⌘B` | `Ctrl+Shift+B` |
| Deck | `toggle_tools_panel` | `⌘⌥B` | `Ctrl+Alt+Shift+B` |
| Deck | `settings` | `⌘,` | `Ctrl+Shift+,` |
| Deck | `select_worker` | `⌘1–9` | `Ctrl+Shift+1–9` |
| Terminal | `copy` | `⌘C` | `Ctrl+Shift+C` |
| Terminal | `paste` | `⌘V` | `Ctrl+Shift+V` |
| Terminal | `scroll_page_up` | `Shift+PageUp` | `Shift+PageUp` |
| Terminal | `scroll_page_down` | `Shift+PageDown` | `Shift+PageDown` |
| Terminal | `scroll_top` | `Shift+Home` | `Shift+Home` |
| Terminal | `scroll_bottom` | `Shift+End` | `Shift+End` |

- SC-1: The set lists only actions that work, and an action joins it when it is built.
- SC-2: An action has at most one binding, and a binding belongs to at most one action.
- SC-3: On Linux and Windows the Super form of each macOS default also works while its action keeps the default binding.
- SC-4: `select_worker` binds modifiers only, and its nine digits are fixed.
- SC-5: Individual bindings replace the two fallback modifier choices of IN-3.

## Editing

| State | Shows | Leaves by |
|---|---|---|
| Idle | Chord, `Change`, and `Reset` when the chord is not the default | `Change` |
| Recording | `Press keys` in place of the chord | A chord, `Escape`, or focus loss |
| Warning | The chord, the warning, `Cancel`, and `Use anyway` | Either button or `Escape` |
| Refused | The chord, the reason, and `Cancel` | A new chord, `Cancel`, or `Escape` |

- SC-6: While recording, a chord is captured and runs no action.
- SC-7: A valid chord without a warning is saved at once.
- SC-8: `Reset` restores the default of one action, and `Reset all` restores every action.
- SC-9: Resetting to a default held by another action is refused and names that action.

| Case | Behavior |
|---|---|
| Recording `select_worker` | The user presses the modifiers with one digit, and only the modifiers are kept |
| `Refused` | `Tab` moves between the chord and `Cancel` |
| Refused `Reset` | The row shows `Refused` with the default chord |

## Conflicts

The first matching row decides.

| Chord | Result |
|---|---|
| Letter, digit, or symbol without a modifier or with `Shift` only | Refused |
| `Enter`, `Tab`, `Escape`, `Backspace`, or an arrow key without a modifier | Refused |
| `Shift+Tab` | Refused |
| `Ctrl+C`, `Ctrl+D`, or `Ctrl+Z` | Refused |
| Chord held by another action | Refused, naming that action |
| Any other chord that a terminal would send to a program | Warning |
| Everything else | Saved |

| Refusal | Text |
|---|---|
| Without `Ctrl`, `Alt`, or `Command` | `<chord> belongs to programs in the terminal. Add Ctrl or Alt.`, and on macOS `Add Ctrl or Command.` |
| `Ctrl+C`, `Ctrl+D`, `Ctrl+Z` | `<chord> belongs to programs in the terminal. Add Shift or Alt.` |
| Held by another action | `<chord> is used by <action name>.` |
| `select_worker` without a digit | `Press the modifiers with a digit from 1 to 9.` |

- SC-23: Pane focus chords of [02-input.md](02-input.md) are not editable, and binding one is refused as held by `Move pane focus`.
- SC-29: On macOS a chord of the menu bar (`⌘Q`, `⌘M`, and `⌃⌘F`) is refused as held by `the menu bar`.
- SC-10: A chord is sent to programs when it holds no Super or Command, is not a default of this file, and is not reserved by SC-25.
- SC-25: On Linux and Windows the deck keeps `Ctrl+Shift+K/D/W` and `Ctrl+Alt+Shift+D/T/Enter` while no action holds them, per IN-9 and IN-3.
- SC-11: The warning reads `Programs in the terminal stop receiving <chord>.`
- SC-12: For `Ctrl+B` the warning adds `tmux uses it as its main key.`

## Matching

- SC-13: A bound chord runs its action and never reaches the pane as input.
- SC-14: The host turns the `copy` chord into the `Key` event `meta+c`, which is the only copy request a terminal viewer accepts.
- SC-15: The host turns each scroll chord into the matching default scroll key event.
- SC-16: The default chord of a rebound terminal action does nothing.
- SC-17: Every visible chord label comes from the live bindings, per IN-24.

## Option key on macOS

| Setting | `Option+B` sends |
|---|---|
| `alt` (default) | `b` with `alt` |
| `text` | The composed character `∫` |

- SC-18: The setting is shown only on macOS.

## Storage

- SC-19: Changes are stored in `<data_dir>/shortcuts.toml`, which holds only bindings that differ from the default.
- SC-20: A write replaces the file atomically, and a failed write keeps the new binding for this run and shows an error.
- SC-21: An unreadable file, unknown action, or invalid chord falls back to the default for that entry and is logged.
- SC-26: Before the first write after such a fallback, the deck copies the file on disk at that time to `shortcuts.toml.bak`.
- SC-28: A file that no longer exists then needs no copy.
- SC-27: If that copy cannot be made, the deck does not replace the file and shows the SC-24 error.
- SC-22: The file is read once at start.
- SC-24: The write error reads `Not saved. The change lasts until the deck closes.`

## Open questions

- TBD: how do chords with a digit or symbol match on non-US layouts?
- TBD: should bindings follow the user to another deck?
