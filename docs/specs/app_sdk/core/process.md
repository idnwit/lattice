# Process

Status: draft
Owns: the runner-facing process contract: spawn templates, process effects, output hooks, lifecycle, replay behavior, and instance termination.

## Design

A runner drives processes only through declared templates and committed effects.

```text
viewer action ─▶ reducer ─commit─▶ effects ─▶ worker process host
                     │                         │
state/delta ◀── runner hooks ◀── output/exit ◀─┘
```

1. A process belongs to exactly one app instance.
2. A runner spawns only commands declared in manifest `[[spawn]]` templates.
3. Template arguments are fixed except typed parameter, port, and secret holes.
4. `Ctx` records effects; the host executes them only after commit.
5. Replay drops process effects because processes already received them.
6. Process output returns through runner hooks, never directly to viewers.
7. `latticed` restart does not kill worker processes.
8. Closing an instance stops its processes and then removes the instance.
9. Force kill is explicit user intent; the platform never escalates automatically.

## Details

### Manifest spawn templates

```toml
[[spawn]]
name = "server"
argv = ["npm", "run", "dev", "--", "--port", "{port.web}"]
env = { TOKEN = "{secret.token}" }
```

| Hole | Source | Rules |
|---|---|---|
| `$SHELL` | Worker login shell | Only legacy shell expansion; fallback `/bin/sh` |
| `{port.<name>}` | Allocated manifest port | Available after instance creation |
| `{secret.<name>}` | Generated instance secret | Prefer `env`; avoid `argv` exposure |
| params holes | Typed create params | TBD: What are the exact syntax and validation rules? |

1. Template `argv` is fixed by the manifest.
2. Runner input never concatenates unrestricted strings into `argv`.
3. The default working directory is the bound project root.
4. A runner chooses only among declared templates at runtime.
5. TBD: Does an empty explicit `cwd` param override the project-root default?
6. TBD: What is the spawn template syntax for parameter substitution?
7. TBD: Does a template declare `io = pty | pipes | none`?

### Permissions

| Permission | Meaning |
|---|---|
| `process_spawn` | Implied by declared `[[spawn]]` templates and confirmed at install |
| `pty_write` | Allows writes to processes of the same instance |

1. No permission allows writes to another instance's processes.
2. TBD: Does `pty_write` also govern resize and signal, or do those need separate fields?

### Effects

| Effect | Meaning | Replay |
|---|---|---|
| `spawn(template)` | Start a declared process | Dropped |
| `write(proc, bytes)` | Write process input | Dropped |
| `resize(proc, size)` | Resize a PTY | Dropped |
| `signal(proc, signal)` | Send a signal | Dropped |
| `trim()` | Mark journal data up to the current clean point as obsolete | Dropped |
| `finish()` | Ask host to close this instance | Dropped |

1. Effects are recorded while a reducer or hook runs.
2. They execute after successful commit.
3. A failed reducer rolls back state and effects together.
4. `write` is the normal path for terminal input.
5. Echo and other output return as process output; the viewer never predicts them.
6. TBD: Are effects ordered within one commit and across concurrent reducers?

### Runner hooks

| Hook | Input | Replayed |
|---|---|---|
| `start` | Initial state and context | Yes, with effects dropped |
| `on_output` | Process reference and bytes | Yes |
| `on_exit` | Process reference and status | Yes |
| `on_gap` | Missing journal history | Yes |
| `resumed` | Replay completion | No; live transition marker |
| `wake` | Timer instant | No; timers are ephemeral |

1. `new`, `start`, `on_output`, `on_exit`, and `on_gap` must be deterministic in their inputs.
2. Private runner memory may exist outside synchronized state.
3. Replay rebuilds private memory from journal history.
4. After replay, `resumed` reissues live-only needs, timers, and size nudges.
5. Timers are not journaled.
6. The host reads `wake_at` after live commits and after `resumed`.
7. TBD: Does output batching use `wake_at` or host-controlled frame timing?

### Process ownership

```text
instance
├─ declared shell process
│  └─ child process tree        ← belongs to shell instance
└─ declared server process
   └─ child process tree        ← belongs to server instance
```

1. A process started manually inside a shell belongs to that shell's instance.
2. No app attaches to another instance's process tree.
3. Instances share no memory, state, journal, or processes.
4. Worker KV sharing does not weaken process isolation.
5. The platform never treats a manually started agent CLI as a managed coding agent.

### Runner presence

1. A normal app has a worker runner.
2. Manifest `runner = "none"` creates a viewer-only app.
3. A viewer-only instance has no worker runner WASM store.
4. It still receives an `iid` and a process-less journal.
5. Its project binding, declared ports, and generated secrets survive restart.
6. Its create params remain visible through platform instance metadata.
7. TBD: Can a viewer-only instance spawn processes later or is process use impossible?

### Instance lifecycle

| Phase | Meaning |
|---|---|
| `starting` | Package loading or `start` running |
| `running` | Runner is live |
| `degraded` | Journal replay hit a gap |
| `failed` | Runner trapped, exceeded limits, or could not restore |
| `closing` | Close, kill, or finish is waiting for process exit |

1. `close` sends `SIGHUP` to every process of the instance.
2. The host waits until all instance processes exit.
3. `kill` sends `SIGKILL`; it is a distinct explicit action.
4. A failed instance remains visible until user-requested close or kill.
5. A runner can request its own termination with `ctx.finish()`.
6. Terminal uses `finish` when its shell exits.
7. TBD: Which close and kill errors are exposed to app clients?

### Output and journal recovery

1. Raw process output does not synchronize to viewers.
2. Runner hooks convert output into synchronized app state.
3. The journal is the recovery source for process output and exits.
4. Journal offsets only grow.
5. A runner may trim history at a clean point.
6. If old history is missing, replay invokes `on_gap` and marks the instance degraded.
7. A runner that never trims depends on the journal budget.
8. TBD: What clean-point helpers should the SDK expose beyond `trim`?

### Ports and secrets in spawns

1. `[ports.<name>]` allocates a free TCP port at instance creation.
2. `[secrets.<name>]` generates 32 random bytes at instance creation.
3. Values live in instance metadata, never in synchronized app state.
4. Spawn substitution occurs in the worker host before process launch.
5. A runner cannot read a generated secret.
6. Prefer environment variables for secrets because `argv` is visible to local users.
7. Detailed secret rules live in [secrets.md](secrets.md).

### Invariants

1. A runner cannot spawn a command outside its manifest templates.
2. Effects execute only after commit and never during replay.
3. Process output reaches viewers only as committed app state.
4. `latticed` restart does not terminate instance processes.
5. Every process belongs to exactly one instance.
6. The platform never escalates close to kill automatically.

### Open questions

- TBD: What are the exact `ProcRef`, `ExitStatus`, signal, and size types?
- TBD: What is the maximum size and rate of one `write` effect?
- TBD: Can a runner restart a crashed declared process without user action?
- TBD: How are process trees attributed on operating systems without reliable ancestry queries?
- TBD: Should standard output and standard error be distinct process streams?
