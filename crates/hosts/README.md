# Hosts

Reusable host-side composition bricks: code that assembles platform capabilities into a running node while staying below product binaries.

| Brick | Responsibility |
|---|---|
| `node` | pairing-validated reusable node runtime composition |
| `package-cache` | durable worker cache of verified app packages |
| `workspace-owner` | sans-IO worker `/workspace` owner: typed tree, action validation, delta batches |
| `proc` | process daemon wire, v1 IPC messages, and sans-IO journal/process state core |

`node` is a library, not the development CLI. Binaries remain thin composition roots and are added separately.
