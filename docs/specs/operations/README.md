# Operations specs

Status: draft
Owns: operational contracts outside the app SDK and product UI layers.

## Design

Operations specs describe how Lattice is installed, updated, and operated. They compose the core system contract but do not extend the app SDK.

| File | Owns |
|---|---|
| [install-update.md](install-update.md) | Installer behavior, release channels, binary updates, relay bootstrap, and user services |
| [logs.md](logs.md) | Boundary between node-local operational logs and other contract layers |

## Details

Operations specs are auxiliary contracts. They must not redefine transport, synchronization, app capabilities, app behavior, or product UI.

### Open questions

- TBD: should operations remain a separate spec area or merge into core system-model details?
