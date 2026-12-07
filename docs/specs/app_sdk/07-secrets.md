# Secrets

Status: draft
Owns: the app-facing contract for generated per-instance secrets and their use in spawn templates.

Abstract: manifest secrets are random per-instance values injected into process launches. The worker generates the value at instance creation and substitutes it into spawn templates. App code and synchronized state never see the value.

```mermaid
flowchart TB
    decl["[secrets.token]"] --> gen["create generates 32 random bytes"] --> meta["instance meta"] --> sub["spawn env or argv substitution"]
```

- SC-1. A generated secret belongs to one instance.
- SC-2. The worker generates 32 random bytes at instance creation.
- SC-3. The value lives in instance metadata, never in synchronized state.
- SC-4. Runner and viewer WASM receive no generated-secret read API.
- SC-5. Spawn templates use `{secret.<name>}` in `env` or `argv` per [03-process.md](03-process.md).
- SC-6. Environment variables are preferred because process arguments are locally visible.
- SC-7. User-named secrets are outside this contract.

## Manifest declaration

```toml
[secrets.token]

[[spawn]]
name = "server"
argv = ["jupyter", "lab", "--port={port.web}"]
env = { JUPYTER_TOKEN = "{secret.token}" }
```

- SC-8. Each table entry declares one generated secret.
- SC-9. The secret exists before spawn template expansion.
- SC-10. The value persists with instance metadata across `latticed` restart.
- TBD: What charset and length limit apply to secret names?
- TBD: What text encoding represents the bytes in substitution: hex or base64url?

## Substitution rules

| Location | Allowed | Recommendation |
|---|---|---|
| `env` values | Yes | Preferred |
| `argv` elements | Yes | Avoid for secrets |
| Working directory | TBD: Is substitution allowed? | — |
| App params | No | — |
| Synchronized state | No | — |
| Runner-readable API | No | — |

- SC-11. `{secret.<name>}` substitutes only exact declared names.
- SC-12. Unknown names fail validation or creation.
- SC-13. The platform never writes generated secrets into app state, stream history, logs, or error details.
- SC-14. A spawned process can expose its own environment; app authors must avoid echoing secrets.
- TBD: Are substitutions inside larger strings allowed, or must the whole field be the hole?

## Browser URLs

An app may need a secret in a browser path, such as a notebook token.

```rust
View::browser(Port::Named("web"), "/lab?token={secret.token}")
```

- SC-15. The viewer must not receive the secret value.
- TBD: How does a `{secret.<name>}` in a browser path reach the deck host safely?

## Trust boundary

| Party | Sees generated secret |
|---|---|
| Worker host | Yes, while injecting process launch data |
| Spawned process | Yes, through its env or argv |
| Runner WASM | No |
| Viewer WASM | No |
| Sync streams | No |
| Deck device | No, except unresolved browser-path mechanism |
| Logs | Never |

- SC-16. This contract protects platform data flow; it does not harden against a hostile local OS user.
- SC-17. Prefer short-lived or rotatable application tokens when the service supports them.
- TBD: Does Lattice rotate generated secrets, and how would running services receive rotation?

## Appropriate uses

| Appropriate | Inappropriate |
|---|---|
| Local notebook token | Long-term user credentials |
| Random local service password | Shared state across instances |
| Per-instance authentication cookie seed | Values viewers need to display |
| Local loopback service handshake | Secrets that must rotate independently |

## Lifecycle

- SC-18. Creation generates the value once.
- SC-19. The same value is reused when the instance restarts.
- SC-20. Closing and deleting the instance deletes its instance metadata.
- SC-21. Recreating an instance generates a new value.
- SC-22. Viewer-only instances may have generated secrets even without a runner.
- TBD: Can a user reset a secret without recreating the instance?

## Open questions

- TBD: What is the secret text encoding?
- TBD: Are generated secrets random bytes, random text, or encoded keys?
- TBD: What is the exact failure when a spawn references an undeclared secret?
- TBD: Can a service secret be passed through a file descriptor instead of env or argv?
- TBD: How does the browser host obtain a secret without exposing it to viewer WASM?
- TBD: What host API, if any, exposes user-named secrets in v1?
