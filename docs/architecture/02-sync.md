# 02 — Sync (L2)

Status: historical pre-greenfield design reference — archived design reference, not normative. Where this doc conflicts with [../specs/](../specs/), the specs win. Former status: draft
Owns: the generic data model (state, changes, actions, snapshots), stream kinds, wire messages, compaction.

## Summary

Everything that moves between nodes is a **stream**: an ordered, signed, append-only log of **changes** per writer, plus **snapshots** that let late readers start fast.
Readers never write a stream. They send **actions**; the owner applies them and the effects come back as changes.
One model covers terminal screens, agent events, metrics, and multi-device config.

## Model

```
Stream   { id, owner, kind, schema, key_epoch }
Change   { stream, writer, seq, prev_hash, ts, payload, sig }   // per-writer append-only
Snapshot { stream, covers: {writer → seq}, payload | blob_hash, sig }
Action   { target: stream, id, name, payload }                   // request, not state
Blob     { blake3_hash, ciphertext }                             // verified streaming
```

- `state` = snapshot + changes after it. Readers fold changes into state with the kind's `apply`.
- Single-writer streams: `covers` is one `seq`.
- Multi-writer streams (`Doc`): one log per writer; `covers` is a version vector.
- Signatures cover batches of changes, not each change, so high-rate streams stay cheap.
- Stream `id` (proposed): at most 255 bytes; non-empty segments of `[a-z0-9._-]` separated by `/`, no leading or trailing `/`. Example: `inst/42/state`.

## Stream kinds

| Kind | Writer | Change | Snapshot | Compaction | Used for |
|---|---|---|---|---|---|
| `Log` | single | append entry | optional checkpoint | drop by age/size; never coalesce | TBD: still needed? Raw PTY bytes stay in the instance journal on the worker (04-worker.md) |
| `State` | single | delta of a typed state (06-apps.md › State), with `version` | full state | queue of the last 1024 deltas; older readers get the full state | app instance state, `worker/apps`, `worker/workspaces` |
| `Series` | single | batch of points | rollups | downsample old points to coarser buckets | cpu/mem, latency, custom metrics |
| `Doc` | multi | CRDT update bytes (Loro) | CRDT snapshot | merge, then snapshot | user settings only: `user/meta` (proposed) |

Raw PTY bytes stay on the worker, in the instance journal (04-worker.md). Decks get the parsed state only.

## Wire messages

Carried on the control stream and per-stream channels (transport.md). Encoding: postcard in `u32` big-endian length-prefixed frames (D19). Max frame body: 1 MiB (proposed); a longer declared length closes the channel. The postcard enum tag is the message type.

| Message | Direction | Meaning |
|---|---|---|
| `Hello{node_id, device_list_head, versions}` | both | Open session, negotiate versions |
| `List{filter}` → `Streams[...]` | reader → owner | Discover streams (per worker, per process) |
| `Subscribe{stream, have: {writer→seq}, mode: live\|replay}` | reader → owner | Start or resume |
| `Snapshot{stream, covers, payload}` | owner → reader | Sent when `have` is older than compaction point or empty |
| `Change{…}` | owner → reader | Live or replayed changes |
| `Ack{stream, have}` | reader → owner | Flow control; enables coalescing per reader |
| `Unsubscribe{stream}` | reader → owner | Stop |
| `Action{target, id, name, payload}` | reader → owner | Request a state change |
| `ActionResult{id, error, result, detail}` | owner → reader | Outcome; effects arrive as changes. `result`: the encoded reply on success. `error` + `detail`: a stable code; `detail` holds the app's error (postcard) and is empty for a platform error (06-apps.md, Interface) |
| `BlobRequest{hash, ranges}` | any | Fetch content-addressed bytes |

Rules:

1. Resume is always by cursor (`have`). Reconnect never needs a full reload unless compacted.
2. A `State` reader applies a change only at `version == held + 1`. Otherwise it resubscribes and gets a snapshot.
3. A reader behind the retention of a `Log` stream gets `Gap{new_start}` and a snapshot if one exists.
4. Actions are typed per stream schema. Owners validate and may reject.
5. Unknown message types return `Error{unsupported}`. They never close the connection.

## Shared UI state (proposed)

The worker owns all shared UI state. A deck is a remote view of it. Every deck shows the same thing.

1. Each worker serves one `State` stream, `worker/workspaces`, schema version `1`. It holds that worker's workspace list, sessions, tabs, panes (instance ids, positions, splits), and layouts (07-layouts.md).
2. Only the worker writes `worker/workspaces`. A deck subscribes to it and sends actions. A deck never writes it.
3. The worker keeps this state on disk, so a `latticed` restart restores it (04-worker.md, Principle rule 2).
4. A deck keeps only device-local state: focused pane, scroll, window size, and its active worker (specs/core/01-connectivity.md, UI rules 9–13).
5. A deck without a link to the worker cannot edit. It refuses the action, shows a message, and queues nothing.
6. The tree is one hierarchy per worker: worker → workspace → session → tab → slot. A layout belongs to one tab of one worker and never spans workers (07-layouts.md).
7. The worker manages its tree: create, rename, close, reorder. A deck shows a change only after the worker confirms it in the stream.
8. A deck keeps the `worker/workspaces` stream of every connected worker subscribed, not only the active worker's. A switch of the active worker changes only which tree shows: no resubscribe, no reload.
9. A stalled or offline worker keeps its last tree on the deck, marked stalled. Its actions are refused with `deck.offline` (rule 5; proposed).
10. A deck keeps a viewer for every tab of every connected worker (specs/features/workspaces-sessions.md › Remote view).

11. On disk (proposed): `worker/workspaces.toml`, next to `config.toml` and `decks`, under the `worker/` lock (mode 0700, exclusive `flock`). Each change is written atomically: a synced temporary file (mode 0600) renamed over the old one. A missing file is an empty tree. Format: TOML, `schema = 1`, then `version` and `next_id`, then `[[workspace]]` (`id`, `name`, `folder`), `[[workspace.session]]` (`id`, `name`), `[[workspace.session.tab]]` (`id`, `name`), and one `layout` table per tab: a 07-layouts `Node` tagged by `kind` (`split`, `tabs`, `stack`, `grid`, `slot`; a `slot` names `app`, `widget` and `iid`). An unknown `schema` fails the load with `ui.schema`, an invalid tree with `ui.invalid`.
12. Actions (proposed): `workspace.create`, `workspace.rename`, `workspace.delete`, `session.create`, `session.rename`, `session.close`, `session.move`, `tab.create`, `tab.rename`, `tab.close`, `tab.move`, `tab.set_layout`. A workspace is a folder path and an ordered list of sessions; a session an ordered list of tabs; a tab has exactly one layout. Each success raises the tree's `version` by 1. A refused action changes nothing. Refusal codes: `workspace.not_found`, `session.not_found`, `tab.not_found`, `proc.not_found` (a slot names an iid the worker does not run; checked by `tab.create` and `tab.set_layout`), `layout.invalid`, `ui.invalid_name`, `ui.invalid_folder`, `ui.bad_index`, `ui.not_empty` (rule 13).
13. A branch node is deleted only when it is empty (proposed): `workspace.delete` only for a workspace with no sessions, `session.close` only for a session with no tabs. Otherwise the worker refuses with `ui.not_empty` and the tree stays as it was. A tab is a leaf: `tab.close` needs no empty check here.

TBD: pane actions (split, close, resize) beyond `tab.set_layout`?
TBD: `ForEach`, `props` and `platform` of the 07-layouts model in the stored tree?
TBD: the message a refused offline edit shows, and where (design-change.md)?
Stalled stays a status of its own and shows yellow (owner, proposed; specs/core/01-connectivity.md › Worker status). TBD: are tree actions refused while stalled, or sent as FR8 sends input?

## Encryption

- On a live connection, QUIC already encrypts end-to-end. Payloads may travel in clear inside it.
- Anything stored by a non-owner (relay mailbox, backup peer, another device) is encrypted with the user content key (identity-security.md). Storage sees ciphertext + signatures and can verify hash chains without the key.

## Multi-device `Doc` sync

- Each device appends Loro updates to its own log. Devices exchange logs with `Subscribe{have}` like any stream.
- The meta tree (Loro movable tree) holds config and app settings. Large values are blobs referenced by hash.
- Layouts and workspace state leave the meta tree. They move to the worker's `worker/workspaces` stream (proposed, Shared UI state).
- Devices sync directly when both are online. When not, an optional ciphertext store relays (infrastructure.md).
- Why Loro: Rust core, WASM build, movable tree without cycles, stable 1.x. Rejected: iroh-docs (no E2E), Automerge + Keyhive (alpha), Willow (immature).

## Examples

| Thing | Streams |
|---|---|
| Apps and instances on a worker | `worker/apps` State · actions `create`, `close` (06-apps.md) |
| Workspaces, sessions, tabs, panes, layouts on a worker | `worker/workspaces` State, schema version `1` · actions in Shared UI state, rule 12 (proposed) |
| Worker config | `worker/config` State: resolved values, sources, `read_at`. No actions in v1 (specs/features/settings.md) |
| Shell (`terminal` instance) | `inst/<iid>/state` State (screen, scrollback) · actions `input`, `resize` |
| claude-code (`coding_agent` instance) | TBD after M1 |
| Worker health (`metrics` instance) | `inst/<iid>/state` State (rollups) · TBD: keep `Series` or fold it into typed state? |
| User settings | `user/meta` Doc: config and app settings only (proposed) |

## Open questions

- TBD: retention defaults per kind (raw PTY ring size, event log age).
- TBD: does `Series` need server-side query (range + resolution), or only subscribe?
