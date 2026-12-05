# Ports

Status: draft
Owns: the runner-facing port contract: declared instance ports, detected project listeners, and the worker listener capability.
Capability id: `dev.lattice.ports`, version 1. Sides: runner and viewer.

## Design

Apps can receive stable declared ports and observe listeners owned by their project.

```text
manifest [ports.web] ─▶ create allocates port ─▶ spawn uses {port.web}
process tree listens ─▶ worker detects ─▶ Ports::listeners()
```

1. `[ports.<name>]` allocates a free TCP port when the instance is created.
2. The runner reads it with `ctx.port(name)`.
3. Spawn templates substitute it as `{port.<name>}`.
4. `Ports::listeners()` exposes TCP listeners owned by project instance process trees.
5. The detected list is the same for every deck.
6. Port forwarding is device-local and belongs to [../ui/deck-ports.md](../ui/deck-ports.md).
7. Apps never open arbitrary network listeners through this capability.

## Details

### Declared instance ports

```toml
[ports.web]

[[spawn]]
name = "server"
argv = ["npm", "run", "dev", "--", "--port", "{port.web}"]
```

1. At `create`, the worker allocates a free TCP port for each declared name.
2. The allocated value is stored in instance metadata.
3. The value survives `latticed` restart with the instance.
4. It is not synchronized app state.
5. `ctx.port("web")` returns the allocated port to the runner.
6. `{port.web}` substitution works in spawn `argv` and `env`.
7. TBD: What happens if another process binds the port before the app process starts?
8. TBD: Are port names `[a-z][a-z0-9_]*` and what is their length limit?

### Viewer access to declared ports

1. A viewer does not call `ctx.port`.
2. A browser host view can reference a declared port by name.
3. `View::browser(Port::Named("web"), path)` is the preferred app-facing use.
4. TBD: Can a viewer read numeric declared ports for non-browser UI?

### Detected listeners permission

```toml
[caps."dev.lattice.ports"]
version = 1
read = ["{project}"]
```

1. `{project}` scopes detection to the project bound to the calling instance.
2. The worker authoritatively checks the scope.
3. An instance cannot list listeners of another project.
4. TBD: Is `read` the final permission field name when no methods exist?

### Listener need

| Need | Env value |
|---|---|
| `Ports::listeners()` | `Got<&Listeners>` |

Each listener row contains:

| Field | Meaning |
|---|---|
| `port` | TCP port in LISTEN state |
| `iid` | Owning app instance |
| `process` | Process identity or display label |

1. Only sockets owned by process trees of the project's instances are included.
2. The list reflects worker state, not deck forwarding state.
3. Ordering is platform-defined; apps must not rely on scan order.
4. TBD: What exact type identifies `process`?
5. TBD: Are IPv4 and IPv6 loopback listeners merged or separate rows?
6. TBD: Are UDP listeners included later?

### Detection semantics

```text
process spawn/change or scan tick
        │
        ▼
worker process-tree socket scan
        │
        ▼
project listener set
```

1. Detection is observational, not proof that a service is ready.
2. A listener can disappear between environment update and use.
3. Apps should render stale-listener failure as a normal recoverable state.
4. Scan timing is implementation detail.
5. TBD: Should the SDK expose host and address family for each listener?

### Relationship to browser views

| `Port` form | Meaning | Required authority |
|---|---|---|
| `Named(name)` | Declared port of the same instance | Port belongs to that instance |
| `Detected` | Sole listener of the instance process tree | Exactly one detected listener exists |
| `Fwd(port)` | Worker loopback port chosen by app | `dev.lattice.deck.ports` forward grant |

1. `Detected` fails when the instance has zero or multiple listeners.
2. Browser connectivity is a deck concern and is specified in [../ui/deck-ports.md](../ui/deck-ports.md).
3. Worker listener observation does not itself authorize arbitrary forwarding.

### Appropriate uses

| Use | Pattern |
|---|---|
| Dev server | Declare `[ports.web]`, spawn with `{port.web}`, browse `Port::Named("web")` |
| Notebook | Declare a port and token secret; pass both to the server |
| Port panel | Read `Ports::listeners()` and combine with deck forwarding state |
| Health display | Treat detection as presence, not readiness |

### Invariants

1. An app sees listeners only for its bound project.
2. A declared port value never changes during the instance lifetime.
3. A generated port is never exposed as mutable synchronized state.
4. Listener detection alone grants no forwarding right.
5. Deck listener state never alters the worker-detected list.

### Open questions

- TBD: Does port allocation bind the port temporarily to keep it reserved?
- TBD: What happens when allocation finds no free port?
- TBD: Can an app declare several ports and is there a maximum count?
- TBD: Should the worker expose process command names in listener rows?
- TBD: How are listeners attributed when a process forks or execs another program?
