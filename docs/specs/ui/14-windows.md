# 14 — Windows

Status: draft
Owns: detached windows — what can move into its own OS window, how it comes back, and what each window keeps for itself.

Abstract: on a desktop deck the user can move one session or one tab into its own OS window, for example onto a second monitor. Detaching moves the display and never copies it, so the old place shows a placeholder. Every window belongs to the one deck process of [00-frame.md](00-frame.md), and nothing here reaches a worker.

## Windows

| Window | Shows | How many |
|---|---|---|
| Main | The whole frame of [00-frame.md](00-frame.md) | Exactly 1 |
| Session | One session: its tab bar and active tab | At most 1 per session |
| Tab | One tab, without a tab bar | At most 1 per tab |

- WN-1: Detaching a session or a tab moves its display into a window of its own.
- WN-2: Detaching changes no shared state, sends nothing to a worker, and works offline.
- WN-3: A detached window shows only its content and a status bar with its worker name and link state.
- WN-4: Settings, add worker, create project, worker rail, worker panel, and extension regions exist only in the main window.
- WN-5: A shortcut does nothing in a window that does not show what it acts on.
- WN-6: The OS title of a detached window is `<session or tab title> — <worker name>`.
- WN-7: A new window takes the size and position the platform gives it.

## Where content shows

The first matching row decides.

| Content | Shown in |
|---|---|
| A detached tab | Its tab window |
| A tab of a detached session | The session window |
| Anything else | The main window |

- WN-8: Every other place of detached content shows the placeholder `Shown in another window` with a `Bring back` button.
- WN-9: The placeholder of a session replaces its tab bar and panes.
- WN-10: The placeholder of a tab replaces only its panes, and its tab row stays.
- WN-11: A tab detached from a session window gets its own window.
- WN-12: A tab that is already detached keeps its window when its session is detached or brought back.

## Lifecycle

```mermaid
stateDiagram-v2
    [*] --> Docked
    Docked --> Detached: Open in new window
    Detached --> Docked: Bring back, window closed, or window cannot open
    Detached --> [*]: the worker removed the content
```

| Event | Result |
|---|---|
| A detached window closes | Its content comes back, and nothing is killed or asked |
| The main window closes | The deck quits with all its windows |
| The worker removes the tab or session | Its window closes |
| The worker link is lost | The window stays and shows its last content with the link state |
| The window cannot open | The content comes back and the failure is logged |
| The deck restarts | Everything is in the main window |

- WN-13: Bringing content back changes no selection in the window it returns to.
- WN-14: Detached windows are not stored, and restoring them after a restart is later work.

## Entry points

| Entry | Main window | Session window | Tab window |
|---|---|---|---|
| Tab context menu | Detaches that tab | Detaches that tab | — |
| Session context menu | Detaches that session | — | — |
| `open_in_new_window` shortcut | Detaches the active tab | Detaches the active tab | Brings the tab back |

- WN-15: The menu item reads `Open in new window`, and `Bring back` while the target is detached.
- WN-16: The shortcut on a placeholder brings that content back.
- WN-17: The shortcut does nothing while Settings is shown.

## What each window keeps

- WN-18: Each window has its own worker, session, active tab, and pane focus.
- WN-19: A detached window never changes worker or session, whatever another window selects.
- WN-20: Input goes to the worker of the window it was made in.
- WN-21: A new window starts on the tab and pane focused in its old place, or on the first pane of its tab.
- WN-22: Focus context of [05-focus-composition.md](05-focus-composition.md) comes only from the main window.
- WN-23: A changed shortcut or app setting applies to every open window at once.

## Dialogs

- WN-24: A dialog shows only in the window that opened it.
- WN-25: The app picker, rename prompt, and confirmation dialog exist once per deck, so opening one closes any that another window has open.
- WN-26: A dialog closes with its window, and a call it already sent continues.
- WN-27: A tab made by the app picker becomes active in the window that opened the picker, if that window is still open.

## Terminal size

One instance may be placed in several tabs, so two windows can show one terminal with different sizes.

- WN-28: While several windows have one terminal focused, only the one of them that was active last sends its size.
- WN-29: A window that becomes active sends the size of its focused terminal when the terminal has another size.
- WN-30: No other window answers a size change with its own size.

## Open questions

- TBD: should detached windows and their positions be restored after a restart?
- TBD: should a tab be detachable by dragging it out of the tab bar?
