# App specs

Status: draft
Owns: the index of app specs and their place in the spec taxonomy.

Abstract: Specs have four layers. This directory is the `apps/` layer.

| Layer | Location | Covers |
|---|---|---|
| core | [../core/06-system-model.md](../core/06-system-model.md), [../core/01-connectivity.md](../core/01-connectivity.md), [../core/04-sync-protocol.md](../core/04-sync-protocol.md) | Nodes, sync, ownership |
| app_sdk | [../app_sdk/](../app_sdk/) | Native capabilities, runner SDK, viewer SDK, manifest permissions |
| apps | here, one file per app | The design and implementation contract of one app |
| ui | `docs/specs/ui/` | The generic interaction frame and the mechanisms apps extend it with |

1. A built-in app is an ordinary app on the same SDK as third-party apps (06-apps.md › v1 scope).
2. An app spec pins what the app does: its manifest, params, state shape, capability use, and lifecycle.
3. An app spec never covers native capability internals (they live in [../app_sdk/](../app_sdk/)); user interaction follows the generic mechanisms of the ui layer, and app-specific presentation detail is implementation-time.
4. Facts an app spec needs from a capability are references to the owning capability file, never copies.

## Index

| Spec | App | Id | Kind | Instance mode |
|---|---|---|---|---|
| [00-demo.md](00-demo.md) | Demo app | `dev.lattice.demo` | `demo` | `worker` |
| [01-terminal-shell.md](01-terminal-shell.md) | Terminal shell | `dev.lattice.terminal` | `terminal` | `pane` |
| [02-coding-agent.md](02-coding-agent.md) | Coding agent | TBD | `coding_agent` | `pane` |
| [03-files-manager.md](03-files-manager.md) | Files manager | TBD | `files` | `project` |
| [04-file-viewer.md](04-file-viewer.md) | File viewers and editors | TBD | `files` | `pane` |
| [05-port-forwarding.md](05-port-forwarding.md) | Port forwarding | TBD | TBD | `project` |
| [06-worker-stats.md](06-worker-stats.md) | Worker stats | `dev.lattice.stats` | `stats` | `worker` |

Child specs: [01-terminal-emulation.md](01-terminal-emulation.md) owns terminal query replies and the keyboard protocol; [01-terminal-viewport.md](01-terminal-viewport.md) owns scrolling and selection; [01-terminal-copy.md](01-terminal-copy.md) owns copy and clipboard writes; [01-terminal-gridscreen.md](01-terminal-gridscreen.md) owns the terminal `GridScreen` domain type; [01-terminal-gridscreen-encoding.md](01-terminal-gridscreen-encoding.md) owns its wire encoding; [01-terminal-shell-rpc.md](01-terminal-shell-rpc.md) owns terminal shell action wire schemas; [01-terminal-settings.md](01-terminal-settings.md) owns the terminal settings. None is an app.

TBD: what are the app ids for the built-ins beyond `dev.lattice.terminal` and `dev.lattice.stats`? Candidates: `dev.lattice.files`, `dev.lattice.ports`, `dev.lattice.coding-agent`.

## Sources

1. App model, state, interface, manifest, lifecycle (historical pre-greenfield design reference; the specs here are normative): [../../architecture/06-apps.md](../../architecture/06-apps.md).
2. Capability contracts (`dev.lattice.fs`, `dev.lattice.ports`, `dev.lattice.deck.ports`, `app-state`): [../app_sdk/](../app_sdk/).
3. Product interaction contracts: `docs/specs/ui/`.

## Open questions

- TBD: does each built-in app get one spec, or do the file extensions share one with the files manager?
