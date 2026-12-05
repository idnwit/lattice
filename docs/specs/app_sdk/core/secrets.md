# Secrets

Status: draft
Owns: the app-facing contract for generated per-instance secrets and their use in spawn templates.

## Design

Manifest secrets are random per-instance values injected into process launches.

```text
[secrets.token]
      │
      ▼
create generates 32 random bytes
      │
      ▼
instance meta ──▶ spawn env or argv substitution
```

1. A generated secret belongs to one instance.
2. The worker generates 32 random bytes at instance creation.
3. The value lives in instance metadata, never in synchronized state.
4. A runner cannot read the value.
5. A viewer cannot read the value.
6. Spawn templates use `{secret.<name>}` in `env` or `argv`.
7. Environment variables are preferred because process arguments are locally visible.
8. User-named secrets are a separate permission and are not this contract.

## Details

### Manifest declaration

```toml
[secrets.token]

[[spawn]]
name = "server"
argv = ["jupyter", "lab", "--port={port.web}"]
env = { JUPYTER_TOKEN = "{secret.token}" }
```

1. Each table entry declares one generated secret.
2. The secret exists before spawn template expansion.
3. The value persists with instance metadata across `latticed` restart.
4. TBD: What charset and length limit apply to secret names?
5. TBD: What text encoding represents the bytes in substitution: hex or base64url?

### Substitution rules

| Location | Allowed | Recommendation |
|---|---|---|
| `env` values | Yes | Preferred |
| `argv` elements | Yes | Avoid for secrets |
| Working directory | TBD: Is substitution allowed? | — |
| App params | No | — |
| Synchronized state | No | — |
| Runner-readable API | No | — |

1. `{secret.<name>}` substitutes only exact declared names.
2. Unknown names fail validation or creation.
3. No other free-form expansion is implied.
4. The platform never writes generated secrets into app state, stream history, logs, or error details.
5. A spawned process can expose its own environment; app authors must avoid echoing secrets.
6. TBD: Are substitutions inside larger strings allowed, or must the whole field be the hole?

### Browser URLs

An app may need a secret in a browser path, such as a notebook token.

```rust
View::browser(Port::Named("web"), "/lab?token={secret.token}")
```

1. The viewer must not receive the secret value.
2. Secret resolution in host-view paths is unresolved.
3. The leading candidate is host-side scoped resolution for the viewing instance.
4. TBD: How does a `{secret.<name>}` in a browser path reach the deck host safely?

### Trust boundary

| Party | Sees generated secret |
|---|---|
| Worker host | Yes, while injecting process launch data |
| Spawned process | Yes, through its env or argv |
| Runner WASM | No |
| Viewer WASM | No |
| Sync streams | No |
| Deck device | No, except unresolved browser-path mechanism |
| Logs | Never |

1. Local users with sufficient operating-system access may inspect process environments or arguments.
2. This contract protects platform data flow; it does not harden against a hostile local OS user.
3. Prefer short-lived or rotatable application tokens when the service supports them.
4. TBD: Does Lattice rotate generated secrets, and how would running services receive rotation?

### User-named secrets boundary

1. Manifest `[secrets.*]` means generated instance secrets only.
2. The permission for user-named secrets is `named_secrets`.
3. User-named secret storage, lookup, and user interface are outside this document.
4. TBD: What capability or host API exposes user-named secrets?

### Appropriate uses

| Appropriate | Inappropriate |
|---|---|
| Local notebook token | Long-term user credentials |
| Random local service password | Shared state across instances |
| Per-instance authentication cookie seed | Values viewers need to display |
| Local loopback service handshake | Secrets that must rotate independently |

### Lifecycle

1. Creation generates the value once.
2. The same value is reused when the instance restarts.
3. Closing and deleting the instance deletes its instance metadata.
4. Recreating an instance generates a new value.
5. Viewer-only instances may have generated secrets even without a runner.
6. TBD: Can a user reset a secret without recreating the instance?

### Invariants

1. The platform never writes generated secrets into synchronized app state.
2. The platform never writes generated secrets into journal payloads as metadata.
3. Runner and viewer WASM receive no generated-secret read API.
4. The platform injects secrets only into configured launch data and approved host-side substitutions.
5. Platform logs never contain secret values.

### Open questions

- TBD: What is the secret text encoding?
- TBD: Are generated secrets random bytes, random text, or encoded keys?
- TBD: What is the exact failure when a spawn references an undeclared secret?
- TBD: Can a service secret be passed through a file descriptor instead of env or argv?
- TBD: How does the browser host obtain a secret without exposing it to viewer WASM?
- TBD: Are user-named secrets read by runners, spawned processes, or both?
