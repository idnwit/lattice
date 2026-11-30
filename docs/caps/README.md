# Capabilities

Status: draft
Owns: the index of capabilities. Core, contract, ABI, and manifest: [../architecture/18-capabilities.md](../architecture/18-capabilities.md). Decision: D63.

Each file here is the app-facing contract of one capability: id, sides, methods, needs, permission, invariants, open questions. Service internals live in `docs/architecture/`.

| Capability | Id | Sides | Crates ([proposal](../architecture/18-capabilities.md)) | Internals |
|---|---|---|---|---|
| [fs.md](fs.md) | `dev.lattice.fs` | runner, viewer | `caps/fs/{api,worker,deck}` | [14-fs.md](../architecture/14-fs.md), [15-fs-watch.md](../architecture/15-fs-watch.md) |
| [ports.md](ports.md) | `dev.lattice.ports` | runner, viewer | `caps/ports/{api,worker}` | [16-tunnel.md](../architecture/16-tunnel.md) › Port detection |
| [deck-ports.md](deck-ports.md) | `dev.lattice.deck.ports` | viewer | `caps/ports/{deck-api,deck}` | [16-tunnel.md](../architecture/16-tunnel.md), [19-deck-proxy.md](../architecture/19-deck-proxy.md) |
| [kv.md](kv.md) | `dev.lattice.kv`, `dev.lattice.deck.kv` | runner; viewer | `caps/kv/{api,worker,deck}` | — |
| [ide.md](ide.md) | `dev.lattice.deck.ide` | viewer | `caps/device/` (ide) | [17-ssh-ingress.md](../architecture/17-ssh-ingress.md) |
| [clipboard.md](clipboard.md) | `dev.lattice.deck.clipboard` | viewer | `caps/device/` (clipboard) | — |
| [notify.md](notify.md) | `dev.lattice.deck.notify` | viewer | `caps/device/` (notify) | — |

1. `dev.lattice.<name>` is a worker-side or two-sided capability. `dev.lattice.deck.<name>` is deck-only (owner decision).
2. A viewer call to a worker-side capability goes through the deck host, which stamps the principal and proxies it over the link.
3. Deck-only capabilities never send their effects or data to the worker (18-capabilities.md › Who does what).

## Open questions

- TBD: which capability saves a worker file to the local disk of a deck (a `dev.lattice.deck.files` capability)?
- TBD: which capability opens an external URL on the deck?
