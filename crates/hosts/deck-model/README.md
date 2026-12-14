# lattice-deck-model

Sans-IO deck shell model.

The crate ingests validated `/workspace`, `/projects`, and `/instances` schema-version-1 state snapshots, applies encoded view trees through the VE-29 two-phase gate, keeps per-instance reconciliation baselines, projects structural surfaces, composes a minimal desktop shell frame, and routes shell input either to device-local chrome or to canonical input-event bytes.

It owns no rendering, networking, threads, timers, or WASM runtime. Those boundaries belong to the GPUI adapter `lattice-deck-gpui`, `lattice-deck-session`, and the `lattice-deck` binary.

## Interface

- `DeckModel::upsert_worker` installs worker chrome metadata or merges it into the existing worker; the first worker becomes active. Because the worker id is the identity key, re-upserting never wipes workspace, directory, viewer baselines, or focus context.
- `DeckModel::set_link` mutates only the link state of one worker; every other piece of worker state survives link transitions. `LinkState` carries the `docs/specs/ui/03-feedback.md` vocabulary: label, glyph mark (`LinkMark`), and status-bar copy.
- Each `PlacementFrame` carries its `focused` flag (WS-29), worker link, and `PaneStaleness` (WS-32, WS-33, WS-45). A failed placement keeps its last accepted main-surface nodes (WS-35, WS-42, WS-43).
- `ingest_workspace`, `ingest_projects`, and `ingest_directory` accept schema-version-1 sync `Node` snapshots as a whole or preserve the prior snapshot. `project_tree(worker)` projects the confirmed records into the worker-panel ordering and `projects_confirmed(worker)` distinguishes confirmed-empty from not-yet-confirmed: known projects by creation ordinal, sessions in `/workspace` order, and synthetic rows after known projects for sessions whose project record is absent (PS-1..7, PS-19).
- `apply_view_tree` implements the VE-29 two-phase gate and returns `Accepted`, `Incompatible`, or `Malformed` without hiding that distinction from the host.
- `record_refusal` folds a host-reported refusal, such as a failed app intent, into the instance's not-delivered notice with its code and label (FB-24, FB-25); shown content is untouched (FB-26). `set_viewer_unavailable` marks an instance this deck has no viewer for, so its placement shows `PlacementContent::Unavailable` (PP-48).
- `shell_frame` projects title bar, rail, workspace placements, and eligible extension fragments into one value consumed by the UI adapter.
- Extension fragments at one point order by application id, then instance id (EX-36). The focused project is derived from the focused instance's current directory record (FC-4).
- `render_scope(worker, iid)` returns the `RenderScope` the host turns into `RenderEnv` (FC-9): the instance's project binding and the worker's focus context.
- `needs_viewer(worker, iid)` is the deck's attachment policy: a placed instance, or a live `worker` or `project` instance that declares extension points (ID-14..17).
- `route_input` returns `InputRoute::Chrome` after device-local chrome mutation or `InputRoute::Viewer` with canonical input-event bytes. Disabled, absent, incompatible, malformed, wrong-surface, and wrong-widget targets are rejected before any bytes exist. Viewer input is additionally refused while the worker link is unusable (anything but `Connected` or `Stalled`; WS-44), when the target instance has no live (`running` or `degraded`) directory record, and when the target lives in a focus-ineligible, undeclared, or shape-invalid extension fragment. Extension fragments are validated against the structural shape rules of `docs/specs/app_sdk/09-extensions.md`; the numeric depth and item caps are not enforced because the spec leaves their values unspecified.

The model is deterministic and sans-IO. Callers own viewer rendering, sync replication, network order, clocks, and persistence.
