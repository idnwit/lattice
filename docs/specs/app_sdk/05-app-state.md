# App state directory

Status: draft
Owns: the worker `app-state` directory scope accessed through `fs` and isolated per app and instance binding.

Abstract: Apps store small durable state as files inside an `app-state` directory under the worker data directory instead of using a separate key-value protocol. Access goes through the `fs` capability of [04-fs-async.md](04-fs-async.md) and stays confined outside every project repository. This spec replaces the removed KV contract.

```mermaid
flowchart LR
    app["runner (fs capability)"] --> root["data_dir/app-state/<app_id>/<scope>/"]
    scope["worker | projects/<id> | instances/<iid>"] --> root
```

## Directory layout and isolation

- AS-1: Apps persist durable non-synchronized state as regular files through [04-fs-async.md](04-fs-async.md) inside their granted `app-state` directory rather than through a separate KV subsystem.
- AS-2: Every worker `app-state` root lives under `<data_dir>/app-state/` outside all project roots and survives `latticed` restarts and worker reboots.
- AS-3: Each directory is scoped to `(app_id, binding)` where `binding` matches the app's `worker`, `project`, or `pane` mode of [00-instance-modes.md](00-instance-modes.md).
- AS-4: Canonical paths map `worker` to `<app_id>/worker/`, `project` to `<app_id>/projects/<project_id>/`, and `pane` to `<app_id>/instances/<iid>/`.
- AS-5: An app never reads or writes another app's directory, another project's directory, or other entries inside `data_dir` (FS-28).
- AS-6: Shared synchronized app state travels through [../core/04-sync-protocol.md](../core/04-sync-protocol.md), never through `app-state` files.
- AS-7: Platform-owned stores, such as the deck listener engine's enabled-forward set of [06-ports.md](06-ports.md), stay in platform stores and are not duplicated in `app-state`.
- AS-8: Deck-local viewer preferences use [07-settings.md](07-settings.md) rather than worker `app-state`.

## Permissions and lifecycle

- AS-9: Worker `app-state` access requires an explicit manifest `fs` capability declaration at `level = "app-state"` starting in API `1.4.0`.
- AS-10: Granting `app-state` `fs` never grants access to project source files or `global` host paths.
- AS-11: Total bytes per `(app_id, binding)` directory are bounded by `APP_STATE_MAX_BYTES` (`code const`), and writes past the limit fail with `too-large` or `denied`.
- AS-12: Removing a project record or closing a `pane` instance deletes or schedules reclamation of its corresponding `app-state` subtree; exact retention grace is `TBD`.

## Open questions

- TBD: Should project or pane removal delete its `app-state` directory immediately or after a retention window?
- TBD: Do viewers later need a deck-local `app-state` directory beyond [07-settings.md](07-settings.md)?
