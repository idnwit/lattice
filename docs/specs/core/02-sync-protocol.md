# 02 — Sync protocol

Status: draft
Owns: the normative stream, action, resume, security, and canonical-stream contract between nodes.
Mechanism lives in [architecture/](../../architecture/): sync model 02, app hosts 06, worker state 04, identity security 03.
This spec defines protocol behavior only. App reducer implementation, WASM ABI, process journals, and UI rendering stay outside it.

## Design

Everything exchanged between nodes is a **stream** or a **blob**.

```text
reader ── Action ──▶ owner ── commit ──▶ stream
reader ◀── Snapshot | Change ── owner
```

1. A stream is an ordered, signed, append-only log of changes per writer, plus snapshots.
2. A `State` replica holds a snapshot and applies deltas in contiguous version order.
3. A reader never mutates a stream directly. It sends an action to the owner.
4. The owner validates the action, runs it atomically, and emits committed effects as changes.
5. A failed action emits no state. Its result is only a reply to the caller.
6. Decks render committed state only. They never predict shared or app state.
7. Resume uses a cursor. A reconnect sends only missing history, or a snapshot after compaction.
8. Live sync rides inside end-to-end encrypted QUIC. Non-owner storage holds ciphertext only.
9. Raw process output stays on the worker. Sync carries reducer-produced state and deltas only.
10. Large binary values use blake3-addressed blobs, not typed state.

Canonical streams:

| Stream | Kind | Writer | Holds |
|---|---|---|---|
| `worker/apps` | `State` | worker | App instances |
| `worker/workspaces` | `State` schema 1 | worker | Shared UI tree |
| `worker/config` | `State` | worker | Resolved worker config |
| `inst/<iid>/state` | `State` | worker | One app instance |
| `user/meta` | `Doc` | each device | User-scope settings |
| `logs/events` | TBD | TBD | Not defined |

The worker owns shared UI state in `worker/workspaces`. Every deck is a remote view of the same tree. The tree is `worker → workspace → session → tab → slot`; layouts never span workers. A deck changes it only by action and shows it only after stream confirmation. Focus, scroll, window size, and active worker stay device-local.

## Details

### Scope and data model

- SP-1. Every datum exchanged between nodes is a stream or a blob.
- SP-2. A stream declares `id`, `owner`, `kind`, `schema`, and `key_epoch`.
- SP-3. A stream id is at most 255 bytes.
- SP-4. A stream id uses non-empty `/`-separated segments of `[a-z0-9._-]`.
- SP-5. Each writer has one append-only log inside a stream.
- SP-6. A change identifies its stream, writer, and sequence number.
- SP-7. Each writer's sequence numbers increase monotonically.
- SP-8. A change carries `prev_hash`, `ts`, payload, and optional signature data.
- SP-9. A snapshot covers a cursor and carries a payload or blob hash.
- SP-10. A cursor maps each writer to the highest sequence number received.
- SP-11. A cursor never moves backwards.
- SP-12. Replica state is a snapshot plus all changes after its covered cursor.
- SP-13. A delta is the encoded change set from one committed reducer call.
- SP-14. An action carries target stream, correlation id, name, and payload.
- SP-15. An action is a request, never authoritative state.
- SP-16. A blob is addressed by its blake3 hash.
- SP-17. Large binary values never enter typed state.

### Stream kinds

| Rule | Kind | Writers | Change | Snapshot | Compaction |
|---|---|---:|---|---|---|
| SP-18 | `Log` | 1 | Append entry | Optional checkpoint | Age or size; never coalesced |
| SP-19 | `State` | 1 | Typed delta | Full state | Keep bounded deltas, then snapshot |
| SP-20 | `Series` | 1 | Point batch | Rollups | Downsample old points |
| SP-21 | `Doc` | Many | CRDT update | CRDT snapshot | Merge, then snapshot |

- SP-22. Raw PTY bytes and process history are not sync streams.

### Wire protocol

- SP-23. Messages use postcard encoding.
- SP-24. Each frame has a `u32` big-endian body-length prefix.
- SP-25. A frame body is at most 1 MiB.
- SP-26. A longer declared length or malformed frame closes the channel.
- SP-27. The postcard enum tag identifies the message type.
- SP-28. Message variants are append-only.
- SP-29. Retired message tags are never reused.
- SP-30. `Hello{node_id, device_list_head, versions}` opens a session and negotiates versions.
- SP-31. `List{prefix?}` discovers streams; `Streams` returns their metadata.
- SP-32. `Subscribe{stream,have,mode}` starts or resumes a stream.
- SP-33. Subscribe mode is `live` or `replay`.
- SP-34. `Snapshot{stream,covers,payload|blob_hash}` starts a replica at a covered cursor.
- SP-35. `Change` carries one live or replayed change.
- SP-36. `Ack{stream,have}` reports reader progress for flow control and may enable coalescing.
- SP-37. `Gap{stream,new_start}` reports compacted `Log` history.
- SP-38. `Unsubscribe{stream}` stops a subscription.
- SP-39. `Action{target,id,name,payload}` requests a state change.
- SP-40. `ActionResult{id,error,result,detail}` returns the outcome for `id`.
- SP-41. `result` is the encoded success reply and is empty on error.
- SP-42. `error` is absent on success and a stable code otherwise.
- SP-43. `detail` holds the postcard app error and is empty on success and platform errors.
- SP-44. `BlobRequest{hash,ranges?}` requests content-addressed bytes.
- SP-45. `Blob{hash,bytes}` returns bytes for a requested hash.
- SP-46. `Error{code}` reports a stable protocol error.
- SP-47. Unknown message types return `Error{unsupported}` and keep the connection open.

Message tag assignments are fixed for compatibility:

| Tag | Message | Note |
|---:|---|---|
| 0 | `Hello` | Session and version negotiation |
| 1 | `List` | Stream discovery |
| 2 | `Streams` | Discovery result |
| 3 | `Subscribe` | Start or resume |
| 4 | `Snapshot` | Covered state |
| 5 | `Change` | Log entry or delta |
| 6 | `Ack` | Reader cursor |
| 7 | `Gap` | Compacted `Log` range |
| 8 | `Unsubscribe` | Stop |
| 9 | `Action` | Request |
| 10 | `ActionResult` | Outcome |
| 11 | `BlobRequest` | Hash request |
| 12 | `Error` | Non-fatal error |
| 13 | `Blob` | Hash response |
| 14 | `PairRequest` | Pairing protocol |
| 15 | `PairOk` | Pairing protocol |
| 16 | retired | Never reuse |
| 17 | retired | Never reuse |

### Ordering, resume, and compaction

```text
have empty or too old ──▶ Snapshot ──▶ live Changes
have inside retention ──▶ missing Changes ──▶ live Changes
Log reader too old ──▶ Gap{new_start} ──▶ snapshot if available
```

- SP-48. Resume always uses the reader cursor.
- SP-49. Reconnect requires no full reload unless needed history was compacted.
- SP-50. A `live` subscription sends missing history, then live changes.
- SP-51. A `replay` subscription sends history without switching to live delivery.
- SP-52. A `State` stream's version is its worker's sequence number.
- SP-53. A `State` snapshot covers the worker at its snapshot version.
- SP-54. A `State` replica applies a delta only at `version == held + 1`.
- SP-55. Any other `State` version requires a full-state resubscription.
- SP-56. An empty, unknown, compacted, or ahead cursor receives full state.
- SP-57. A `State` owner retains the last 1024 deltas.
- SP-58. A reader older than retained deltas receives full state.
- SP-59. `State` versions start at `unix_ms << 20`, saturating. The low 20 bits hold commits.
- SP-60. Later boots produce versions greater than all earlier boot versions.
- SP-61. A pre-restart cursor receives full state after restart.
- SP-62. A delta that fails to apply requires full-state resynchronization.
- SP-63. A `Log` reader behind retention receives `Gap{new_start}` and any available snapshot.
- SP-64. A `Series` reader behind compaction receives downsampled points.
- SP-65. `Doc` readers exchange missing per-writer logs before applying updates.
- SP-66. Raw process history never crosses the wire as history.

### Ownership, actions, and reducers

- SP-67. A reader changes a stream only through an action.
- SP-68. Actions are typed by the target stream schema.
- SP-69. The owner validates action names, payloads, and permissions.
- SP-70. A reducer call is atomic.
- SP-71. A successful reducer call commits at most one delta.
- SP-72. A reducer call that changes nothing emits no delta.
- SP-73. A failed reducer call rolls back and emits no state.
- SP-74. A refused action changes no authoritative state.
- SP-75. Action results are never stored as stream history.
- SP-76. Action results are never replayed as state.
- SP-77. Action results are never required to render state.
- SP-78. Readers never predict or optimistically mutate authoritative state.
- SP-79. A submitted action is not automatically resent after link loss.
- SP-80. A missing action outcome is unknown to the caller.
- SP-81. The platform treats application action payloads as opaque bytes.
- SP-82. A stream may expose no actions.

### Security

- SP-83. Payloads inside a live QUIC connection may be plaintext.
- SP-84. Relays and other transport intermediaries see ciphertext only.
- SP-85. Any data stored by a non-owner is encrypted.
- SP-86. Non-owner storage uses the user content key.
- SP-87. Stream history and snapshots carry writer signatures.
- SP-88. Signatures may cover batches of changes.
- SP-89. Non-owner storage must verify hashes and signatures without the content key.
- SP-90. Blob consumers verify the blake3 hash before use.
- SP-91. `key_epoch` identifies the content-key epoch for stored data.

### Canonical streams

| Rule | Stream | Kind | Owner | Contents | Actions |
|---|---|---|---|---|---|
| SP-92 | `worker/apps` | `State` | worker | `{iid, app, package, session, state, procs}` | `create`, `close`, `kill` |
| SP-93 | `worker/workspaces` | `State` | worker | Workspace tree and layouts | Shared UI actions |
| SP-94 | `worker/config` | `State` | worker | Values, sources, `read_at` | None in v1 |
| SP-95 | `inst/<iid>/state` | `State` | worker | App-defined state | App-defined |
| SP-96 | `user/meta` | `Doc` | each device | User-scope settings only | Per-device CRDT writes over direct sync or ciphertext store |
| SP-97 | metrics | TBD | TBD | `Series` or typed `State`? | TBD |
| SP-98 | `logs/events` | TBD | TBD | absent from current specs | TBD |

- SP-99. `worker/apps` instance phases are `starting`, `running`, `degraded`, `failed`, and `closing`.
- SP-100. `worker/workspaces` schema version is 1.
- SP-101. `worker/config` sources are `flag`, `env`, `file`, and `default`.
- SP-102. `inst/<iid>/state` uses one stream per app instance.
- SP-103. Terminal instance actions are `input` and `resize`.
- SP-104. Each member device writes only its own `user/meta` log.
- SP-105. Large `user/meta` values are blobs referenced by hash.

### Shared UI state contract

- SP-106. The worker owns all shared UI state.
- SP-107. Every deck is a remote view of the same worker state.
- SP-108. The hierarchy is worker, workspace, session, tab, slot.
- SP-109. A layout belongs to one tab on one worker.
- SP-110. A layout never spans workers.
- SP-111. A deck stores only device-local view state.
- SP-112. Device-local state includes focus, scroll, window size, and active worker.
- SP-113. A deck changes shared UI state only by action.
- SP-114. A shared UI change is visible only after stream confirmation.
- SP-115. A deck with no usable worker link refuses edits and queues nothing.
- SP-116. `deck.offline` is the local refusal code for an unusable worker link.
- SP-117. A deck keeps `worker/workspaces` subscribed for every connected worker.
- SP-118. Switching active worker must not resubscribe or reload streams.
- SP-119. A deck keeps an `inst/<iid>/state` subscription for every instance referenced by every tab.
- SP-120. A successful tree action raises the tree version by exactly 1.
- SP-121. A refused tree action changes nothing.
- SP-122. `workspace.delete` and `session.close` require an empty branch.
- SP-123. A tab close needs no empty-branch check.
- SP-124. `worker/workspaces` survives a `latticed` restart.
- SP-125. A stalled or offline worker keeps its last tree on the deck.
- SP-126. A workspace names one folder and ordered sessions.
- SP-127. A session holds ordered tabs.
- SP-128. A tab holds exactly one layout.
- SP-129. A layout slot names `app`, `widget`, and a nullable `iid`.
- SP-130. A workspace folder names a worker path.
- SP-131. A shell created in a workspace session starts in that workspace folder.
- SP-132. A pane is a layout slot bound to an app instance.
- SP-133. A pane ends when its bound instance ends.
- SP-134. Instance deletion removes the pane.
- SP-135. Closing instances are skipped during recovery.
- SP-136. A running instance absent from the tree becomes visible exactly once after recovery.
- SP-137. The pane follows the system-model rules for failed and finished instances.

Shared UI v1 actions:

| Area | Actions |
|---|---|
| workspace | `workspace.create`, `workspace.rename`, `workspace.delete` |
| session | `session.create`, `session.rename`, `session.close`, `session.move` |
| tab | `tab.create`, `tab.rename`, `tab.close`, `tab.move`, `tab.set_layout` |

Shared UI refusal codes:

| Area | Codes |
|---|---|
| missing object | `workspace.not_found`, `session.not_found`, `tab.not_found` |
| missing instance | `proc.not_found` |
| invalid request | `layout.invalid`, `ui.invalid_name`, `ui.invalid_folder`, `ui.bad_index` |
| non-empty branch | `ui.not_empty` |
| local refusal | `deck.offline` |

- SP-138. `proc.not_found` means a slot names an unknown iid; `tab.create` and `tab.set_layout` check it.
- SP-139. TBD: do stalled links refuse shared UI actions or send them?
- SP-140. TBD: what are the exact workspace folder validation rules?
- SP-141. TBD: which component owns reattach under worker-owned shared UI state?
- SP-142. TBD: are pane split, close, and resize tree actions or app actions?

### Constants

All values are normative unless marked `TBD`.

| Constant | Value | Rules |
|---|---:|---|
| `PROTOCOL_VERSION` | 1 | SP-30 |
| `MESSAGE_TAGS` | 18 | SP-27–29 |
| Stream id length | ≤ 255 bytes | SP-3–4 |
| Frame body length | ≤ 1 MiB | SP-25–26 |
| State delta retention | 1024 deltas | SP-57–58 |
| Boot epoch | `unix_ms << 20`, saturating | SP-59–61 |
| `worker/workspaces` schema | 1 | SP-100 |
| `seq` type | `u64` | SP-6–7 |
| `Action` id type | `u64` | SP-14 |
| `prev_hash` type | 32 bytes | SP-8 |
| `ts` type | `u64` | SP-8 |
| Blob hash | 32-byte blake3 | SP-16, SP-90 |
| Subscribe modes | `live`, `replay` | SP-33 |

### Open questions

- TBD: what are the `logs/events` owner, kind, schema, retention, and action surface?
- TBD: what are the signature batch envelope and exact uses of `prev_hash`, `ts`, and `sig`?
- TBD: how are `key_epoch` assigned, rotated, and re-encrypted?
- TBD: what are `BlobRequest` range encoding, snapshot blob references, and chunking over 1 MiB?
- TBD: do stalled links refuse shared UI actions or send them?
- TBD: do pane split, close, and resize require actions beyond `tab.set_layout`?
- TBD: do `ForEach`, `props`, and `platform` belong in stored layouts?
- TBD: does `Log` remain a supported kind for canonical streams?
- TBD: does `Series` remain separate from typed `State` for metrics?
- TBD: what are `Series` retention defaults and range query semantics?
- TBD: how do we guard wall-clock steps backwards across worker boots?
