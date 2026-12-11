# Operations specs

Status: draft
Owns: operational contracts outside the app SDK and product UI layers.

Abstract: Operations specs describe how Lattice is installed, updated, and operated. They compose the core system contract but do not extend the app SDK.

| File | Owns |
|---|---|
| [01-install-update.md](01-install-update.md) | Installer behavior, release channels, binary updates, relay bootstrap, and user services |
| [02-logs.md](02-logs.md) | Boundary between node-local operational logs and other contract layers |
| [03-dev-cli.md](03-dev-cli.md) | Development CLI harness for relay, protocol test nodes, probes, outputs, and test mode |

Operations specs are auxiliary contracts. They must not redefine transport, synchronization, app capabilities, app behavior, or product UI.

## Open questions

- TBD: should operations remain a separate spec area or merge into core system-model details?
