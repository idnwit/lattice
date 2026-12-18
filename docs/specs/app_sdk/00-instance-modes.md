# Instance modes

Status: draft
Owns: app instance modes — activation, cardinality, project binding, lifecycle, and UI attachment.

Abstract: every app declares one instance mode. A `pane` instance is created by an explicit open intent, while `project` and `worker` instances are scope singletons whose desired state is running independent of any pane. Instance mode determines scope, cardinality, activation, binding, and lifecycle, and is orthogonal to app kind, process use, and UI surface use.

```mermaid
flowchart TB
    open["user opens app content"] --> paneinst["pane mode: explicit instance"]
    projscope["project exists"] --> projinst["project mode: reconcile project singleton"]
    workerscope["worker exists"] --> workerinst["worker mode: reconcile worker singleton"]
    paneinst --> surfaces["main and extension surfaces"]
    projinst --> surfaces
    workerinst --> surfaces
```

| Mode | Cardinality | Activation | Project binding | Desired lifetime |
|---|---|---|---|---|
| `pane` | Zero or more per worker | Explicit create or open intent | Exactly one project | Until close, kill, or finish |
| `project` | One per `(worker, project, app id)` | Platform reconciliation | Exactly one project | While the project scope exists |
| `worker` | One per `(worker, app id)` | Platform reconciliation | None in v1 | While the worker scope exists |

## Manifest declaration

```toml
instance_mode = "pane"
```

- IM-1: `instance_mode` is `pane`, `project`, or `worker`.
- IM-2: An absent `instance_mode` means `pane`.
- IM-3: Instance mode is orthogonal to the app `kind` vocabulary.
- IM-4: A manifest declaring `project` or `worker` together with `runner = "none"` is invalid.
- IM-5: Package identity is not part of a scoped singleton key.

## Pane mode

- IM-6: A pane-mode instance starts only after an explicit create or open intent.
- IM-7: Several instances of one pane-mode app may coexist on one worker.
- IM-8: A pane-mode instance binds exactly one project at creation per [04-fs.md](04-fs.md).
- IM-9: When a later schema defines non-empty create params, they belong to the explicit create intent and are non-secret metadata visible to attached decks.
- IM-10: Close, kill, finish, failure, and process ownership follow [03-process.md](03-process.md).
- IM-11: A pane placement is an attachment to an instance, not the instance itself.
- IM-12: Closing the last pane placement of a pane-mode instance closes that instance.
- IM-13: A pane-mode instance that has not yet held a placement stays open until an explicit close.
- IM-44: The v1 explicit create and close intents are `instance.create` and `instance.close` of [00-instance-rpc.md](00-instance-rpc.md).

## Scoped modes

`project` and `worker` are scoped modes.

- IM-14: Scoped behavior does not depend on viewer presence.
- IM-15: The platform reconciles scoped instances without waiting for a user open intent.
- IM-16: v1 uses eager scope reconciliation and defines no lazy scoped activation.
- IM-17: v1 derives scoped desired state from the provisioned package inventory and existing project records.
- IM-18: Opening content from a scoped app attaches to the existing scope singleton.
- IM-19: Opening content from a scoped app never creates another instance of that scope.
- IM-20: Every deck attaching to the same worker resolves the same scope singleton.
- IM-21: Scoped instances start with empty create params, and no user create form exists in v1.
- IM-22: Closing a placement of a scoped instance removes only that placement.
- IM-23: Runner exit ends the actual instance but does not remove its desired scope.
- IM-24: Failure does not delete a scoped desired state before supervisor reconciliation.
- IM-25: A scoped instance whose package is unavailable remains desired but not running.
- IM-26: v1 defines no user stop or disable intent for a scoped instance.
- IM-27: A worker reboot creates fresh scoped instances when their scopes and packages are available.

| Desired input | v1 rule |
|---|---|
| Package inventory | Worker-durable built-in cache per [12-package-provisioning.md](12-package-provisioning.md) |
| Scoped create params | Empty at runtime; every manifest param must be optional or defaulted |

## Project mode

- IM-28: The singleton key of a project-mode instance is `(worker, project, app id)`.
- IM-29: The platform reconciles one project-mode instance for every existing project on the worker.
- IM-30: A project-mode instance binds exactly one project per [04-fs.md](04-fs.md).
- IM-31: Project-level 1.3.0 `fs` and `net` resources and `app-state` directories use that binding.
- IM-32: Process working-directory behavior follows [03-process.md](03-process.md).

## Worker mode

- IM-33: The singleton key of a worker-mode instance is `(worker, app id)`.
- IM-34: The platform reconciles the worker-mode singleton whenever the worker runs.
- IM-35: A worker-mode instance binds no project in v1.
- IM-36: Project-bound file calls, including `fs-read` and project-level 1.3.0 `fs`, are unavailable to a worker-mode instance in v1.
- IM-45: Project-level 1.3.0 `fs` and `net` resources are unavailable to a worker-mode instance, and global-level resources remain available.
- IM-37: Project-bound `app-state` is unavailable to a worker-mode instance in v1.

| Capability | Worker-mode v1 rule |
|---|---|
| `app-state` | Worker-bound scope per [05-app-state.md](05-app-state.md) |
| Process cwd | Follows [03-process.md](03-process.md) |
| Declared ports | Available for the instance per [06-ports.md](06-ports.md) |
| Project listener detection | Unavailable in v1 |
| `open` effect | URI targets only; project-relative targets unavailable |

## UI attachment

- IM-38: Instance existence and UI placement are separate facts.
- IM-39: A scoped main surface renders only through explicit placements in v1.
- IM-40: Persistent scoped presence uses extension surfaces rather than implicit pane placement.
- IM-41: Surface composition follows [01-view-tree-surfaces.md](01-view-tree-surfaces.md) and [09-extensions.md](09-extensions.md).
- IM-42: Focus-based extension visibility follows [10-focus-composition.md](10-focus-composition.md).
- IM-43: Deck discovery of extension-only instances follows [11-instance-directory.md](11-instance-directory.md).

## Lifecycle comparison

| Event | Pane mode | Project or worker mode |
|---|---|---|
| User opens app content | May create a new instance | Attaches to the scope singleton |
| User closes a placement | Last placement closes the instance; otherwise only the placement closes | Placement closes; desired instance remains |
| Runner exits | Finish or failure per [03-process.md](03-process.md) | v1: phase `failed` once the re-instantiation budget is spent, per WR-55 of [15-wasm-runtime.md](15-wasm-runtime.md) |
| `latticed` restarts | Restarts with unchanged `iid` per [11-instance-recovery.md](11-instance-recovery.md) | Desired scopes are restored or reconciled |
| Worker reboots | No survival guarantee | Fresh desired-running instances are created when available |
| Project record is removed | Bound instance closes | Desired scope ends and the instance closes |
| Package update | No hot migration guarantee | Scoped instances restart on the updated package |
| Second deck opens same content | Attaches according to workspace state | Attaches to the same scope singleton |

- TBD: when process-using apps land, do scoped runners restart with bounded exponential backoff instead of staying `failed`?
