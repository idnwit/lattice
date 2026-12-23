# Known issues

Defects and limits that are tracked here and not fixed yet.
Normative behavior stays in `docs/specs/`, and milestones stay in [docs/ROADMAP.md](docs/ROADMAP.md).

| Rule | Detail |
|---|---|
| Id | `NET-<n>` for unstable networks, `RUN-<n>` for restarts, `COPY-<n>` for selection and copy, `TERM-<n>` for terminal input and drawing, `TEST-<n>` for tests. Ids are never reused. |
| State | `open`, `investigating`, `fixed` |
| Detail | Each id links to its GitHub issue, which holds the evidence, the options, and the next steps. |
| Close | Close the issue, set `fixed` and name the commit, in the commit that fixes it or a later one. |

## Unstable networks

| Id | State | Issue |
|---|---|---|
| [NET-1](https://github.com/idnwit/lattice/issues/162) | open | The last characters of a long burst can show late on a lossy link |
| [NET-2](https://github.com/idnwit/lattice/issues/163) | open | A deck with the intent stream cannot type into an older worker |
| [NET-3](https://github.com/idnwit/lattice/issues/164) | open | Input delivery is untested on a real lossy or relayed network |
| [NET-4](https://github.com/idnwit/lattice/issues/165) | open | A program's copy made while disconnected is applied after the reconnect |
| [NET-5](https://github.com/idnwit/lattice/issues/166) | open | One bad stream ends the deck's connection loop to a worker |

### NET-1: the last characters of a long burst can show late on a lossy link

First reported as a frozen screen during fast typing at 100 ms delay and 5% loss.
The freeze was not a network defect: each key made the deck redraw, so a debug build could not keep up with the keys on any link.
IN-27 and IN-28 of [docs/specs/ui/02-input.md](docs/specs/ui/02-input.md) fix it.

After that fix, 900 characters typed at 118 per second, in a debug build:

| Link | All characters shown after the last key |
|---|---|
| No delay, no loss | 2 s |
| 100 ms delay, 5% loss, one run | 2 s |
| 100 ms delay, 5% loss, another run on a busy host | 11 s |

- No input was lost in any run.
- The QUIC congestion window of the worker fell from 84,000 to 2,400 bytes under loss.
- TBD: Does the small congestion window cause the late characters, or the busy host?
- TBD: How does a release build behave?

### NET-2: a deck with the intent stream cannot type into an older worker

- A worker built before RPC-38 stops accepting streams on a connection after it sees an unknown channel.
- Input then waits without a notice, and the panes of that worker stop updating.
- Workers from RPC-38 on skip a bad stream, so later channels do not cause this again.
- An installed older worker cannot be repaired from the deck.
- Workaround: upgrade the deck and the worker together.
- This was read in the code and not run with an old worker.
- TBD: Should the deck detect an older worker and say that it needs an upgrade?

### NET-3: input delivery is untested on a real lossy or relayed network

- The automated slow-link test uses an in-memory transport with delay and no loss.
- The lab adds delay and loss to a direct link between two containers.
- TBD: How does typing behave through the relay, and on Wi-Fi or mobile links?

### NET-4: a program's copy made while disconnected is applied after the reconnect

- TV-57 of [docs/specs/apps/01-terminal-copy.md](docs/specs/apps/01-terminal-copy.md) is not met, because a viewer cannot see that its state was resubscribed.
- A program that copies text while the deck is disconnected replaces the clipboard after the reconnect.
- It happens only when that terminal is focused in the active deck window, and the clipboard notice shows.
- TBD: Which host signal tells a viewer of a resubscribe? Recreating the viewer would lose its scroll position and selection.

## Restarts

Both were seen once in the lab on 2026-12-22 and are not explained yet.

| Id | State | Issue |
|---|---|---|
| [RUN-1](https://github.com/idnwit/lattice/issues/167) | open | The deck can show `connected` with old content while the worker is not connected |
| [RUN-2](https://github.com/idnwit/lattice/issues/168) | open | A terminal looks healthy after `latticed-proc` dies |

### RUN-1: old content shown as connected after a worker restart

- The worker container was restarted, and the deck showed `offline`, then `connected`, with the old screen.
- The worker logged the deck's connection only 26 s after its start.
- Text typed in between did not show on the screen.
- TBD: Is that input lost, or sent to the new shell?

### RUN-2: a terminal looks healthy after `latticed-proc` dies

- `latticed-proc` was killed while a terminal was open.
- The pane kept its prompt and its green state, and typed text did not show.
- IDR-27 of [docs/specs/app_sdk/11-instance-recovery.md](docs/specs/app_sdk/11-instance-recovery.md) requires the terminal to show as failed.

## Selection and copy

| Id | State | Issue |
|---|---|---|
| [COPY-1](https://github.com/idnwit/lattice/issues/169) | open | A triple click can select one history row too many |

### COPY-1: a triple click can select one history row too many

- It needs a wrapped line that crosses the top of the screen, and a program that redraws the first screen row with the same text.
- TV-64 of [docs/specs/apps/01-terminal-viewport.md](docs/specs/apps/01-terminal-viewport.md) sees no change then, so the viewer keeps the old wrap.
- Copying then gives two lines instead of one.
- A history page that arrives after a newer screen may have the same effect.
- Both were read in the code and not run.

## Terminal input and drawing

TERM-1 to TERM-4 were seen in the lab on 2026-12-23, in a debug build.
TERM-5 and TERM-6 follow from the specs and were not seen.

| Id | State | Issue |
|---|---|---|
| [TERM-1](https://github.com/idnwit/lattice/issues/170) | open | Text typed into the first terminal of a fresh worker can be lost without a notice |
| [TERM-2](https://github.com/idnwit/lattice/issues/171) | open | Shift+Enter submits in a coding agent that runs inside tmux |
| [TERM-3](https://github.com/idnwit/lattice/issues/172) | open | Line drawing shows as letters such as `qqqq` in a program without UTF-8 |
| [TERM-4](https://github.com/idnwit/lattice/issues/173) | open | The force kill chord did nothing once, just after leaving Settings |
| [TERM-5](https://github.com/idnwit/lattice/issues/174) | open | A truncated paste could still run part of a command |
| [TERM-6](https://github.com/idnwit/lattice/issues/175) | open | `Close` waits without end when a program ignores it |

### TERM-1: early text is lost in the first terminal

- The command was typed about 8 s after the tab was created, and never reached the shell.
- A second tab took text at once, so only the first start is slow.
- TBD: Is the text dropped by the deck or by the worker, and how long is the gap in a release build?

### TERM-2: Shift+Enter submits inside tmux

- Seen in Claude Code 2.1.355 under tmux 3.4 with default key settings; outside tmux it adds a line.
- TBD: Does tmux with `extended-keys on` pass the chord through Lattice?

### TERM-3: line drawing shows as letters

- Seen in tmux 3.4 on a worker with an empty `LANG`.
- The emulator ignores `ESC ( 0`, `SO`, and `SI`, which select the DEC line-drawing character set.

### TERM-4: the force kill chord did nothing once

- The same steps worked on the next try, and typing after Settings worked three times out of three.

## Tests

| Id | State | Issue |
|---|---|---|
| [TEST-1](https://github.com/idnwit/lattice/issues/176) | open | The installed stats package test can time out on a busy machine |
| [TEST-2](https://github.com/idnwit/lattice/issues/177) | open | The terminal is unchecked on IBus, Wayland, macOS, and a release build |
