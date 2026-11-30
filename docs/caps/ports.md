# Capability: ports

Status: draft
Owns: the detected listeners of a project, as seen by apps.
Id: `dev.lattice.ports`, version 1. Sides: runner, viewer. Internals: [16-tunnel.md](../architecture/16-tunnel.md) › Port detection. Decision: D60.

## Methods

None. Forwarding is per deck: [deck-ports.md](deck-ports.md).

## Needs

| Need | Env value | Backed by |
|---|---|---|
| `Ports::listeners()` | `Got<&Listeners>`: `{port, iid, process}` per TCP listener of the project | Worker stream `prj/<prj>/ports` |

1. The worker lists sockets in `LISTEN` state owned by the process trees of the project's instances.
2. The list is the same for every deck.
3. TBD: UDP listeners?

## Permission

```toml
[caps."dev.lattice.ports"]
version = 1
read = ["{project}"]
```

The host impl answers only for the project bound to the principal `iid`. It also checks every `Subscribe` to `prj/<prj>/ports` (15-fs-watch.md, rule 6).

## Invariants

1. A principal sees only the listeners of its own project. Check: test `ports_of_another_project_are_never_listed`.
