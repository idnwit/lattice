# Deck binary

Status: draft
Owns: the `lattice-deck` binary: its command line, startup order, log file rules, exit behavior, and logs.
Composes [02-logs.md](02-logs.md), [../core/06-system-model.md](../core/06-system-model.md), and [../core/07-pairing-config.md](../core/07-pairing-config.md); it does not redefine pairing or log format.

Abstract: `lattice-deck` is the deck binary of [../core/06-system-model.md](../core/06-system-model.md). It loads the deck config once, opens its local structured log, starts one node, binds every pinned worker, and runs one main window. This spec owns its command line, startup order, log file rules, exit classes, and shutdown.

## Command line

- DK-1: The data dir follows PAIR-15 of [../core/07-pairing-config.md](../core/07-pairing-config.md), with `--data-dir` taking precedence and defaulting to `$LATTICE_DATA_DIR` then the platform path.
- DK-2: `--worker` selects the initially active pinned worker and must name one; otherwise startup fails with `deck.usage`.
- DK-3: The deck has no relay option, because worker addresses name their relays (PAIR-76).
- DK-4: `--bind` selects the node UDP bind endpoint; the deck only dials (SM-25).
- DK-5: `--width` and `--height` set the initial size of the main window in points.
- DK-21: Argument grammar or value errors, including unknown flags, are `deck.usage`; `--help` and `--version` print usage or two-field version output (`<package> <build version>`, matching IU-13) and exit zero.

## Startup

| Step | Action | Failure |
|---|---|---|
| 1 | resolve the data dir | `deck.usage` |
| 2 | create or open the deck log of [02-logs.md](02-logs.md) | `deck.io` |
| 3 | load the config snapshot and check role and `--worker` | PAIR class, `deck.role`, `deck.usage` |
| 4 | start the node, load or create the identity, bind the socket | PAIR class, `deck.bind`, `deck.io` |
| 5 | build the host and open the main window | `deck.io`, `deck.window` |

- DK-6: Startup runs the steps in table order and stops at the first failure.
- DK-7: The deck reads its config once at step 3 and never reloads it, except for the workers that pairing adds or updates (PAIR-52).
- DK-8: A log directory or any owned log file unusable, symlinked, or not owner-only at step 2 is `deck.io` (LG-3, LG-17, LG-18).
- DK-9: A node start failure keeps PAIR classes, keeps `node.in_use` (PAIR-75), maps a bind failure to `deck.bind`, and maps other failures to `deck.io`.

## Exit behavior

- DK-10: Failures write `<code>: <message>` followed by LF to stderr and exit nonzero, per DCLI-19 of [03-dev-cli.md](03-dev-cli.md).
- DK-11: A failure to open the main window after startup is `deck.window` and exits nonzero.
- DK-25: A failure to open any other window logs `deck.window` and never stops the deck.
- DK-26: Closing the main window quits the deck with every other window, and closing another window never does.
- DK-27: On macOS the deck has a menu bar with `Quit Lattice` (`⌘Q`), `Minimize` (`⌘M`), and `Toggle Full Screen` (`⌃⌘F`), which gives a way out of full screen.
- DK-12: Quitting the deck shuts the node down, logs `deck stopping` and `deck stopped`, and flushes the log before exiting zero.
- DK-13: A node shutdown failure logs and writes `deck.io: <message>` to stderr without changing the quit exit status.
- DK-14: A log write failure after start follows LG-13 and never stops the deck.

| Code | Meaning |
|---|---|
| `deck.usage` | argument grammar or value error, no data dir, or unknown `--worker` |
| `deck.role` | the config role is not `"deck"` |
| `deck.bind` | the bind socket cannot be bound |
| `deck.window` | a window cannot be opened after startup |
| `deck.io` | log path unusable at start, or node, host, or other fatal I/O |

- DK-15: Config and identity failures keep the PAIR classes of [../core/07-pairing.md](../core/07-pairing.md).

## Logs

- DK-16: The deck log is `<data_dir>/logs/lattice-deck.jsonl` per [02-logs.md](02-logs.md) (LG-1, LG-2, LG-4).
- DK-17: The deck logs start, stop, config load, role and selection failures, worker dial, bind, rebind, and close outcomes, add-worker outcomes, project-create, session-create, and app-picker outcomes, and fatal failures at `INFO` or above.
- DK-18: Add-worker log fields carry only stable codes, the peer id, and non-sensitive outcome booleans; they never carry payload text or the pairing name (LG-22).
- DK-24: Project-create log fields carry only the worker id and stable codes; they never carry project names, folder paths, or RPC payload bytes (LG-16, LG-22).
- DK-22: Session-create log fields carry only the worker id and stable codes; they never carry project ids, titles, or RPC payload bytes (LG-16, LG-22).
- DK-23: App-picker log fields carry only the worker id and stable codes; they never carry app ids, entry names, session or tab ids, project ids, titles, or RPC payload bytes (LG-16, LG-22).
- DK-19: Logs never carry key material, RPC payload bytes, or synchronized state values (LG-14, LG-16).
- DK-20: Per-call and per-frame events are `DEBUG` or lower, so `INFO` volume stays independent of traffic.

## Open questions

- TBD: should `SIGINT` or `SIGTERM` flush the deck log and exit zero like `latticed`?
