# Operations specs

Status: draft
Owns: operational contracts outside the app SDK and product UI layers.

Abstract: Operations specs describe how Lattice is installed, updated, and operated. They compose the core system contract but do not extend the app SDK.

| File | Owns |
|---|---|
| [01-install-update.md](01-install-update.md) | `install.sh`, releases, program updates, install-time pairing, and platform builds |
| [02-logs.md](02-logs.md) | Local log files: location, JSON line format, rotation, retention, redaction |
| [03-dev-cli.md](03-dev-cli.md) | Development CLI harness for relay, protocol test nodes, probes, outputs, and test mode |
| [04-relay.md](04-relay.md) | `lattice-relay` binary: command line, bounds, event loop, exit behavior, logs, status page |
| [05-latticed.md](05-latticed.md) | `latticed run`: command line, inbound serving, worker data dir layout, exit behavior |
| [06-deck.md](06-deck.md) | `lattice-deck`: command line, startup order, log file rules, exit behavior, logs |
| [07-latticed-proc.md](07-latticed-proc.md) | `latticed-proc`: process daemon, socket, IPC, journals, PTY sessions, logs |
| [08-user-services.md](08-user-services.md) | systemd user services of the worker and the relay |

Operations specs are auxiliary contracts. They must not redefine transport, synchronization, app capabilities, app behavior, or product UI.

## Open questions

- TBD: should operations remain a separate spec area or merge into core system-model details?
