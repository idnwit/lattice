# App SDK

Status: draft
Owns: the boundary between the Lattice platform and app authors.

## Design

The App SDK has two surfaces.

```text
app crate
├─ runner on worker ──▶ app_sdk/core
└─ viewer on deck ────▶ app_sdk/ui
```

| Surface | Runs on | Owns |
|---|---|---|
| [core/](core/) | Worker or runner host | Worker-resource capabilities, projects, process effects, files, worker KV, ports, settings, secrets |
| [ui/](ui/) | Deck viewer host | View trees, input events, host views, deck KV, deck ports, clipboard, notifications, IDE opening |

1. Core specs own transport, synchronization, identity, ownership, and reducer mechanics.
2. This layer owns only contracts exposed to app code.
3. Some worker-resource capabilities are viewer-callable; the deck proxies them without moving ownership.
4. Built-in apps compose these contracts; they do not define new platform primitives.
5. Product screens compose app behavior; they do not change SDK semantics.
6. Implementation mechanics stay in `docs/architecture/`.

## Details

### Core contracts

| Document | App-facing subject |
|---|---|
| [core/capabilities.md](core/capabilities.md) | Capability calls, needs, environment values, grants, and determinism |
| [core/projects.md](core/projects.md) | Project identity, root binding, `{project}` scope, and path visibility |
| [core/process.md](core/process.md) | Spawn templates, process effects, output hooks, and instance lifetime |
| [core/fs.md](core/fs.md) | Project file methods, file needs, errors, and file references |
| [core/kv.md](core/kv.md) | Durable worker key-value data for runners |
| [core/ports.md](core/ports.md) | Declared instance ports and detected project listeners |
| [core/settings.md](core/settings.md) | App-declared settings and resolved-value access |
| [core/secrets.md](core/secrets.md) | Per-instance generated secrets and spawn substitution |

### UI contracts

| Document | App-facing subject |
|---|---|
| [ui/view-tree.md](ui/view-tree.md) | Viewer output tree, widgets, keys, and reconciliation |
| [ui/input-events.md](ui/input-events.md) | User input events and viewer responses |
| [ui/host-views.md](ui/host-views.md) | Host-rendered file, media, and browser views |
| [ui/deck-kv.md](ui/deck-kv.md) | Device-local key-value data for viewers |
| [ui/deck-ports.md](ui/deck-ports.md) | Device-local port forwards and browser connectivity |
| [ui/clipboard.md](ui/clipboard.md) | Clipboard effects on the viewing device |
| [ui/notify.md](ui/notify.md) | System notifications on the viewing device |
| [ui/ide.md](ui/ide.md) | Opening project paths in a local IDE |

### Dependency boundary

```mermaid
flowchart TD
    CoreSpecs[core specs] --> SdkCore[app_sdk/core]
    CoreSpecs --> SdkUi[app_sdk/ui]
    SdkCore --> SdkUi
    SdkCore --> Apps[apps]
    SdkUi --> Apps
    Apps --> ProductUi[product ui]
```

1. `app_sdk/core` composes core specs only.
2. `app_sdk/ui` composes core specs and `app_sdk/core`.
3. This layer never redefines stream ordering, cursor resume, pairing, encryption, or worker authority.
4. When a contract needs those rules, it links to `../core/` instead of copying them.

### Naming

| Form | Meaning |
|---|---|
| `dev.lattice.<name>` | Worker-side or two-sided capability |
| `dev.lattice.deck.<name>` | Deck-only capability |
| `runner` | Worker-side app part |
| `viewer` | Deck-side app part |
| `iid` | Worker-assigned instance identifier |
| `prj` | Worker-assigned project identifier |

### Open questions

- TBD: Does the project model replace the workspace folder model in core specs?
- TBD: Should the SDK expose a versioned Rust crate API contract separately from these behavior specs?
- TBD: Where does the app-package build and install contract belong in this taxonomy?
- TBD: Which documents own conformance-test names for app developers?
- TBD: Which capability saves a worker file to local disk on a deck?
- TBD: Which capability opens an external URL on a deck?
