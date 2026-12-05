# Worker KV

Status: draft
Owns: the runner-facing durable key-value capability for app data on a worker.
Capability id: `dev.lattice.kv`, version 1. Side: runner.

## Design

Worker KV stores small durable runner data per app and project.

```text
runner ── put/delete ─▶ worker KV scope
runner ◀── prefix entries ── need
```

1. One scope exists per install identity and project.
2. Instances of the same app in the same project share that scope.
3. Instances of different apps never share a scope.
4. Writes are post-commit effects.
5. Reads are needs, not replayed journal inputs.
6. Data persists across runner and `latticed` restarts, and across later instances in the scope.
7. Worker KV is not process state, synchronized state, or a general file store.

## Details

### Permission

```toml
[caps."dev.lattice.kv"]
version = 1
```

1. Declaring the capability grants only the app's own scope.
2. No permission field can name another app's scope.
3. Install identity is the app id plus publisher key after package signing.
4. Before signing, built-in apps are trusted by id.
5. A third-party package whose id collides with an installed app id is refused.
6. TBD: How is an app-id collision checked consistently across decks?

### Scope model

```text
scope = (install identity, project)
```

| Shared by | Not shared by |
|---|---|
| Instances of same app in same project | Different apps |
| Runner restarts in same scope | Same app in another project |
| Instances created after restart | Other workers and decks |

1. The worker stores install identity in instance metadata.
2. The project identity comes from instance creation.
3. TBD: Are per-instance or per-worker scopes added later?
4. TBD: Is a scope removed when the app is uninstalled or project removed?

### Methods

| Method | Meaning |
|---|---|
| `put(key, value)` | Store or replace one value |
| `delete(key)` | Remove one key |

1. Methods are fire-and-forget capability calls.
2. They run after commit like other runner effects.
3. They are never executed during replay.
4. A successful write becomes visible through a matching prefix need.
5. TBD: Does a failed write surface as tagged failure only, or also in the need state?

### Needs

| Need | Env value |
|---|---|
| `Kv::prefix(prefix)` | `Got<&Entries>` for keys under `prefix` |

1. Prefix reads are level-triggered.
2. The value reflects current committed contents, not a historical snapshot.
3. Entries are opaque bytes to the platform.
4. Apps own encoding, schema evolution, and conflict handling.
5. TBD: What ordering guarantee applies to keys inside `Entries`?

### Limits

| Limit | Proposed value |
|---|---:|
| Key length | 256 bytes |
| Value length | 64 KiB |
| Total per scope | 1 MiB |

1. A write over a limit fails and changes nothing.
2. Binary values are allowed within the value limit.
3. Larger data belongs in project files or process-owned storage, not KV.
4. TBD: Are key bytes required to be valid UTF-8?

### Appropriate uses

| Appropriate | Inappropriate |
|---|---|
| Expanded directories in a file tree | Large file contents |
| Port pins and remaps | Secrets |
| Small durable preferences for one project | Shared synchronized app state |
| Compact indexes that can be rebuilt | Data another app must read |

### Determinism

1. `Kv::prefix` data is environment input.
2. `on_env` never runs during replay.
3. State derived from KV must follow the determinism rules in [capabilities.md](capabilities.md).
4. Exact process reconstruction must derive from process output.
5. Durable preferences may reload from KV after `resumed`; replay logic must not depend on them.
6. TBD: Should runner startup wait for initial KV needs before `resumed` completes?

### Invariants

1. An app never reads or writes another app's scope.
2. Instances in different projects never share one scope.
3. A write over the limit changes nothing.
4. KV write effects are not process journal entries.
5. Replay output does not depend on KV availability.

### Open questions

- TBD: What exact binary encoding and size accounting define the scope total?
- TBD: Are write conflicts last-writer-wins within simultaneous instances?
- TBD: How are corrupt or undecodable scoped entries reported?
- TBD: Is there an atomic compare-and-set or batch write operation?
- TBD: What storage file format and location in the worker data dir are public stable facts, if any?
