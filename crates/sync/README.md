# sync — owner-to-replica state replication

The Lattice data-sync platform: typed state trees replicate from one owner
to replicas over RPC channels. Specs: `docs/specs/core/04-sync-protocol.md`
and its children `04-sync-state.md` and `04-sync-resume.md`.

| Child | Responsibility |
|---|---|
| `state` | Pure state tree: node types, paths, ops, validation, canonical encoding |
| `wire` | `SyncMessage` postcard envelope codec |
| `owner` | Sans-IO owner engine: journal, snapshots, hello and resync handling |
| `replica` | Sans-IO replica engine: phases, watermark, desync detection |
| `channel` | Binding of owner and replica engines to RPC channel streams |

Layering inside the composite: `state` is the bottom, `wire` encodes it,
`owner` and `replica` are sibling engines over both, and `channel` binds
them to RPC streams. The composite implements R3.1 through R3.6.

Storage: per SP-88, journal and snapshots live memory-only behind the
owner engine's storage boundary until durable ownership is decided; every
restart breaks continuity and allocates a fresh incarnation.
