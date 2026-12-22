# Known issues

Defects and limits that are tracked here and not fixed yet.
Normative behavior stays in `docs/specs/`, and milestones stay in [docs/ROADMAP.md](docs/ROADMAP.md).

| Rule | Detail |
|---|---|
| Id | `NET-<n>` for unstable networks. Ids are never reused. |
| State | `open`, `investigating`, `fixed` |
| Close | Set `fixed` and name the commit, in the commit that fixes it or a later one. |

## Unstable networks

| Id | State | Issue |
|---|---|---|
| NET-1 | investigating | The deck stops updating during fast typing on a lossy link |
| NET-2 | open | A deck with the intent stream cannot type into an older worker |
| NET-3 | open | Input delivery is untested on a real lossy or relayed network |
| NET-4 | open | A program's copy made while disconnected is applied after the reconnect |

### NET-1: the deck stops updating during fast typing on a lossy link

Found on 2026-12-22 in the Docker UI lab, with a debug build of the ordered intent stream.

**Reproduce**

1. On the worker's outgoing traffic only, set `tc qdisc add dev eth0 root netem delay 100ms loss 5%`.
2. Run `cat` in a terminal.
3. Type 900 characters with 16 ms between keys.

**Result**

- The first 7 to 40 characters appear, then the screen stops for more than 24 s, long after typing ends.
- Worker CPU, worker memory, and the measured link delay stop updating too.
- No input is lost: all of it appears in order after the loss is removed.
- The connection stays up and nothing is logged.
- Both directions keep carrying 50 to 130 small packets per second during the stop.

| Link | Load | Result |
|---|---|---|
| 150 ms delay, no loss | 60 characters, 33 ms apart | All shown |
| 300 ms delay, no loss | 300 characters, 16 ms apart | All shown |
| 100 ms delay, 5% loss | Program output only, one line per 50 ms | Keeps updating |
| 20 ms delay, 1% loss | 10 characters | All shown |
| 20 ms delay, 1% loss | 180 characters | Nothing new after 4 s, one run |
| 100 ms delay, 5% loss | 900 characters, 16 ms apart | Stops, two of two runs |

- TBD: What is the cause?
- TBD: Does the defect predate the intent stream? The older code dropped most of such a burst, so it was not compared.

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
