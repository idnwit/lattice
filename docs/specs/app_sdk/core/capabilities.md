# Capabilities

Status: draft
Owns: the app-facing capability model: calls, needs, environment values, permissions, principals, versioning, and determinism.

## Design

A capability is a versioned typed interface to a platform service.

```text
viewer ── cx.call::<C>() ──▶ capability host
runner ── ctx.call::<C>() ─▶ capability host
viewer/runner ── Needs ◀── Env ── capability host
```

| Concept | Meaning |
|---|---|
| Call | Fire-and-forget effect request |
| Need | Level-triggered input required to render or run |
| `Got<T>` | `Loading`, `Ready(T)`, or `Failed(CapError)` |
| Grant | User-approved capability permission and scope |
| Principal | Instance part or device identity that performs a call |

1. A viewer uses `cx.app()` for shared app intent and `cx.call::<C>()` for platform services.
2. A runner uses reducers for shared app intent and `ctx.call::<C>()` for platform services.
3. Calls are fire and forget. Untagged failures produce a host toast.
4. `.tagged(k)` returns failure as a capability input with the same tag.
5. Needs describe continuous inputs. The host reconciles them and updates `Env`.
6. `Got::Failed` recovers automatically when its cause disappears.
7. Replay uses an empty environment and never replays capability results.
8. Core checks declaration, grant, and side. The capability implementation checks scope.
9. Adding a capability must not change sync, transport, or unrelated apps.

## Details

### Roles and routing

| Caller | Worker-side capability | Deck-side capability |
|---|---|---|
| Runner | Runs locally on the worker | Not callable |
| Viewer | Deck host proxies it to the worker | Runs locally on the deck |

1. The host stamps the principal. Guest code never sets or chooses it.
2. An instance principal has an `iid` and part `runner` or `viewer`.
3. A device principal names the connected device.
4. Worker-side viewer calls use the instance principal with part `viewer`.
5. Runner calls use the instance principal with part `runner`.
6. Deck-only effects never place device-local data on the worker.
7. A call from the wrong side fails with `cap.wrong_side`.

### Capability declaration

A capability is declared as a Rust trait with methods, needs, errors, and permission schema.
The exact macro syntax is implementation detail, but the exposed contract must contain:

| Element | Requirement |
|---|---|
| `id` | Reverse-DNS capability id |
| `version` | Positive integer major version |
| `sides` | `runner`, `viewer`, or both |
| methods | Typed effect calls |
| needs | Typed continuous inputs |
| errors | Stable snake-case wire codes |
| permission schema | Fields, values, and display text for install review |

1. Method and need enums are append-only inside one major version.
2. A breaking change uses a new major version.
3. Hosts may serve several major versions of one capability.
4. Unknown call or need data must fail without panicking the host.

### Manifest declaration

```toml
[caps."dev.lattice.fs"]
version = 1
read = ["{project}"]
write = ["{project}"]

[caps."dev.lattice.deck.notify"]
version = 1
```

1. `dev.lattice.<name>` names a worker-side or two-sided capability.
2. `dev.lattice.deck.<name>` names a deck-only capability.
3. The manifest requests a version and permission fields.
4. Install displays every requested permission using schema-provided display text.
5. The approved grant set is bound to the instance when it is created.
6. A call outside the grant set fails before capability logic runs.
7. TBD: How does an upgrade request additional grants?

### Calls and failures

```text
fire-and-forget:
guest ── call ──▶ host ──▶ effect or host toast

tagged:
guest ── call+tag ──▶ host ── failure ─▶ CapFailed{cap,tag,err} input
```

1. Calls do not return success values.
2. App-visible state must come through app state or needs.
3. A capability error is either a platform error or the capability's own error.
4. Capability-specific error details decode through that capability's typed helper.
5. Calls are not journaled and are not replayed.
6. A runner reissues required ephemeral calls after `resumed`.
7. TBD: Are tagged failure tags unique per caller, per instance, or per input batch?

### Needs and environment

```rust
// Shape only; not final syntax.
fn needs(&self, state: &State, needs: &mut Needs) {
    needs.add(Fs::dir(path));
}

fn render(&self, state: &State, env: &Env) -> ViewTree {
    env.get::<Fs>().dir(path).view(|dir| tree(dir))
}
```

| `Got<T>` state | Meaning |
|---|---|
| `Loading` | The host has not supplied a usable value |
| `Ready(T)` | Current value is available |
| `Failed(CapError)` | The need is unsatisfied; recovery is automatic |

1. Needs are declarative and level-triggered, not event subscriptions.
2. Environment slices are synchronized replicas.
3. `.view(f)` supplies default loading and error views.
4. A need can depend on committed app state.
5. Viewer reconciliation is bounded at two rounds per input, proposed.
6. A viewer that still changes needs after the bound stops reconciling and logs.
7. TBD: What exact inputs reset the two-round viewer reconciliation budget?

### Determinism rules

| Rule | Reason |
|---|---|
| Replay environment is empty | Restore must not depend on external services |
| `on_env` never runs during replay | Capability data is not journal input |
| `on_env` state is invisible to replayed hooks | Replay with and without env must match |
| Capability effects are not journaled | External effects cannot be replayed safely |
| Needs reconcile after live commits and `resumed` | Fresh service state follows recovery |

1. State written by `on_env` must not be read by `start`, `on_output`, `on_exit`, or `on_gap`.
2. Runner `needs` must not read fields written by `on_env`.
3. The conformance test `replay_with_and_without_env_gives_equal_state` checks this contract.
4. A breach corrupts only the offending app's own state.
5. TBD: Is the runner-needs rule checked by lint, test, or both?

### Versioning and availability

1. Nodes advertise supported capability ids and versions during connection setup.
2. Install or create fails with `cap.unavailable` when a required capability is absent.
3. The product UI shows that failure.
4. Capability payload bytes are opaque to the platform core.
5. Stable ids and versions are part of the app compatibility contract.

### Errors

| Code | Meaning |
|---|---|
| `cap.unavailable` | Capability or version is missing |
| `cap.wrong_side` | Caller part may not use this capability |
| capability-specific | Defined by the owning capability document |

TBD: Is the platform denial code `cap.denied`, `denied`, or a capability-prefixed form?

### Invariants

1. Guest code cannot forge its principal.
2. Undeclared or ungranted calls never reach capability logic.
3. Wrong-side calls fail even if generated client code is bypassed.
4. Malformed capability input never panics a host.
5. Replay result does not depend on capability environment.
6. Device-only capability data never crosses to the worker.

### Open questions

- TBD: How are permission re-grants represented when a package upgrade requests more access?
- TBD: What is the exact public Rust signature of `Cx`, `Ctx`, `Needs`, `Env`, and `Got`?
- TBD: How are capability errors displayed when no tagged failure is requested?
- TBD: Should process effects migrate into a `dev.lattice.proc` capability?
- TBD: Which component owns capability conformance-test packaging for third-party apps?
