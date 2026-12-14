# lattice-workspace-owner

Sans-IO owner core of the worker's `/workspace` stream: the typed
session, tab, and placement tree of `docs/specs/app_sdk/14-workspace.md`,
the validation order and errors of
`docs/specs/app_sdk/14-workspace-rpc.md`, and the delta batch of every
applied action. It owns no sync engine, socket, task, clock, randomness,
or instance lifecycle; the composition root registers its stream, commits
its batches, and acts on the instances it reports.

## Shape

- [`WorkspaceCall::decode`] turns one `workspace.*` method and its
  canonical postcard payload into a call; `None` means the call stream
  resets (WSR-6, WSR-16).
- [`Observed`] is the `/instances` root and project-set membership seen
  at the serialized arbitration point (WSPC-33, IR-21).
- [`WorkspaceOwner::handle`] validates one call in WSR-9 order. A
  rejection commits nothing and answers its `WorkspaceError`. An accepted
  action hands its batch to the caller's `commit` closure and applies
  only after it succeeds, so validation and application form one atomic
  step (WSR-14).
- [`Handled::last_placement_closed`] names the instance a detach left with
  no placement anywhere in the workspace; the caller applies IM-12, which
  closes only pane-mode instances (IM-22).
- [`WorkspaceOwner::attaches`] reports whether any placement in the current
  tree still attaches an instance (IM-12).
- [`WorkspaceOwner::stream_spec`] registers `/workspace` at schema version
  1 on a memory journal (WSPC-19, SP-88).

## Validation

| Order | Check | Error |
|---|---|---|
| 1 | session `project` in the set; `session`, `tab`, `placement`, then `instance` present | `unknown_*` |
| 2 | attach: instance phase is not `closing` | `instance_closing` |
| 4 | attach: a pane-mode instance's `project` equals the session's | `project_mismatch` |
| 5 | attach: the tab holds no placement of the instance | `duplicate_attachment` |
| 6 | the next tree passes `workspace_registry_v1` and its snapshot fits `MAX_SNAPSHOT_BYTES` | `bounds_exceeded` |

Row 3, `incompatible_surface`, never fires in schema version 1 (WSR-11).
Row 6 covers every `WSPC_MAX_*` constant, the generic sync tree bounds,
and SP-29 in one whole-tree check of the candidate.

## Ids

Session, tab, and placement ids are `<kind>-<epoch>-<n>`: the kind letter,
the 16-hex-digit epoch passed to [`WorkspaceOwner::new`], and a counter.
Pass the stream incarnation as the epoch, so an id from an earlier owner
lifetime never names a record of this one. Every id stays under
`WSPC_MAX_ID_BYTES`.

## Durability

`/workspace` is durable per `docs/specs/app_sdk/14-workspace-store.md`.
The core stays sans-IO: the caller loads the validated store tree with
`WorkspaceOwner::from_tree` at start (WST-5), and inside the commit
closure it writes the post-action tree it receives beside the batch
before publishing the batch, so a failed write leaves everything
unchanged (WST-3, WST-4). Id allocation checks the live tree, so ids of
loaded records are never reused even if a fresh incarnation collides
(WST-10). The sync journal stays memory-only (SP-88).

## Usage

```rust
use lattice_sync_owner::Owner;
use lattice_workspace::{SessionCreateRequest, WORKSPACE_STREAM, encode_canonical};
use lattice_workspace_owner::{Observed, WorkspaceCall, WorkspaceOwner};

const PROJECT: &str = "5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a";

let incarnation = 7;
let mut workspace = WorkspaceOwner::new(incarnation);
let mut owner = Owner::new();
owner.register_stream(workspace.stream_spec(incarnation)).expect("register");

let request = SessionCreateRequest { project: PROJECT.to_owned(), title: "Build".to_owned() };
let call = WorkspaceCall::decode("workspace.session.create", &encode_canonical(&request))
    .expect("canonical request");
let has_project = |id: &str| id == PROJECT;
// No `/instances` is registered here; a worker passes its directory root.
let observed = Observed::new(None, &has_project);
let handled = workspace
    .handle(&call, &observed, |batch, _next| owner.apply(WORKSPACE_STREAM, batch))
    .expect("commit");
assert_eq!(handled.answer().error(), None);
assert_eq!(owner.state(WORKSPACE_STREAM), Some(&workspace.root()));
```
