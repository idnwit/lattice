# 00 — System model

Status: draft
Owns: product contract, node responsibilities, ownership, process lifetime, app platform, feature boundaries, local control plane, logs, invariants, and limits.

## Design

Lattice is a modular peer-to-peer remote-development terminal. Workers execute persistent work. Decks show and steer workers. No infrastructure node receives plaintext content.

| Node or process | Responsibility |
|---|---|
| Worker | Paired machine running `latticed-proc` and `latticed`. |
| `latticed-proc` | Owns PTY masters, child processes, exits, and journals. Frozen and non-networked. |
| `latticed` | Owns connectivity, sync, app runners, files, hooks, SSH, and local control. |
| Deck | Owns links, replicas, viewers, layouts, input, and device-local state. |
| Relay | Forwards ciphertext and coordinates paths. Holds no content authority. |
| Ciphertext store | Optional mailbox or backup. Holds no content authority. |
| `lattice` CLI | Local control client for pairing and config. |

| Contract area | Rule |
|---|---|
| Product | Terminal-first workspace across machines, with one model on desktop and mobile. |
| Platform | Generic platform; apps supply feature behavior. Agents are ordinary app instances. |
| Worker authority | The worker owns files, processes, shared UI state, instances, and journals. |
| Deck role | The deck is only a remote view. It sends actions and renders confirmed state. |
| State flow | Actions enter runner reducers; commits return state deltas to viewers. |
| Survival | `latticed` and deck restarts never kill worker processes. Journals restore runners. |
| Apps | Immutable packages hold a runner and viewer; app code runs sandboxed with permissions. |
| Control plane | Local, same-user, bounded, and limited to pairing and config. |
| Logs | Node-local, source-scoped, secret-free, and non-fatal on write failure. |

The core loop is `viewer action → runner reducer → process effect → output → committed state/delta → viewer`. A viewer never predicts worker state. It renders only committed state.

Top invariants are end-to-end confidentiality, worker-owned single-writer confirmation, deterministic recovery, instance isolation, explicit failures, and no silent process loss.

## Details

### Purpose and scope

This contract fixes system-wide behavior. The connectivity contract owns pairing, links, recovery, and transport. The sync contract owns streams, cursors, snapshots, actions, and wire formats. UI/UX documentation owns screens, gestures, chords, and visual composition. Architecture documentation owns crates, runtimes, formats, and implementation limits.

### Product contract

SM-1. Lattice is a terminal-first workspace across many machines.
SM-2. Desktop and mobile decks share one semantic model.
SM-3. Coding agents are first-class app instances.
SM-4. The platform stays generic; apps supply feature behavior.
SM-5. Layouts and UI state cross boundaries as data.
SM-6. Executable app code runs sandboxed under declared permissions.
SM-7. Setup requires no open ports, copied SSH keys, or manual forwarding.
SM-8. The worker owns authoritative state for its work.
SM-9. The deck is only a remote view of worker state.
SM-10. Every linked deck sees the same worker-owned tree.
SM-11. A deck changes shared state only by action.
SM-12. A deck sees a shared-state change only after worker confirmation.
SM-13. A deck without a worker link refuses shared-state edits and queues nothing.
SM-14. Switching the active worker changes visibility only.
SM-15. A disconnected worker's last tree remains visible.

### Nodes and responsibilities

SM-16. A worker is a paired machine running `latticed-proc` and `latticed`.
SM-17. `latticed-proc` owns PTY masters, child processes, exits, and journals.
SM-18. `latticed-proc` is app-agnostic, non-networked, and never restarts normally.
SM-19. `latticed` owns connectivity, sync, runners, files, hooks, SSH, and control.
SM-20. `latticed` may restart or upgrade without owning process lifetime.
SM-21. A deck owns links, replicas, viewers, layout interpretation, input, and local state.
SM-22. A deck renders worker state but owns no worker processes or files.
SM-23. A relay forwards ciphertext and coordinates paths without content authority.
SM-24. A ciphertext store is optional mailbox or backup, never authority.
SM-25. The `lattice` CLI is a local control client for pairing and config.

### Identity and trust boundary

SM-26. Every node has an ed25519 `NodeId`.
SM-27. The signed device list is the sole user authority.
SM-28. The worker node key is a fixed-size local secret.
SM-29. Control-plane requests carry no `NodeId` when the socket proves key ownership.
SM-30. Infrastructure nodes see ciphertext and signatures only.
SM-31. A worker runs an app package only when a paired deck supplies it.
SM-32. App permissions never allow one instance to read another.

### Ownership and authority

SM-33. Worker-owned state streams have one writer; readers request changes through actions.
SM-34. A worker owns its workspaces, sessions, tabs, panes, and layouts.
SM-35. The shared hierarchy is worker → workspace → session → tab → pane.
SM-36. The hierarchy belongs to one worker and never spans workers.
SM-37. A workspace represents one folder and an ordered session list.
SM-38. A session owns tabs, app instances, and port forwards.
SM-39. A pane is a layout slot bound to one app instance.
SM-40. Deck-local state is limited to focus, scroll, window size, and active worker.
SM-41. Files are worker-resident; the worker remains their authority.
SM-42. A file changed on the worker since open requires explicit conflict resolution.
SM-43. Logs are node-local operational records, not shared authority.

### State, deltas, and reducers

SM-44. Every user command is an action; no side channels exist.
SM-45. A runner owns instance state and executes reducers.
SM-46. A committed reducer produces at most one delta; an error rolls back.
SM-47. Runner effects run after commit and never during replay.
SM-48. Viewer actions never enter a journal.
SM-49. A viewer renders only committed runner state and never predicts results.
SM-50. A deck applies snapshots and deltas in worker version order.
SM-51. Decks receive parsed state, not raw PTY history.
SM-52. Runner private memory is rebuilt by replay and never synced.

```mermaid
flowchart LR
    Viewer -->|action| Runner
    Runner -->|effect| Proc[latticed-proc]
    Proc -->|output or exit| Runner
    Runner -->|state or delta| Viewer
```

### Process survival and recovery

SM-53. Closing or disconnecting a deck never kills worker processes.
SM-54. Restarting or upgrading `latticed` never kills worker processes.
SM-55. `latticed-proc` is the sole owner of process lifetime.
SM-56. The journal is the sole restore source and stores opaque metadata, output, and exits.
SM-57. Journal offsets only grow; dropped history produces a gap for lagging readers.
SM-58. A runner trims only at a clean point where older output no longer affects state.
SM-59. `latticed` persists shared UI state but no app state.
SM-60. Runner replay is deterministic and suppresses process effects.
SM-61. Recovery reconstructs runners from journals, replays them, then resumes live.
SM-62. Every process belongs to exactly one app instance.
SM-63. A process started inside a shell belongs to that shell's instance.
SM-64. Closing an instance stops its processes, then deletes instance and journal.
SM-65. Force-kill is a distinct user action; the platform never escalates automatically.
SM-66. A failed instance survives `latticed` restart and remains visible until user action.
SM-67. A worker reboot loses journals and processes; no survival is guaranteed.

### Application and extension model

SM-68. An app is one Rust crate producing a runner and a viewer.
SM-69. Both parts share one model and action interface.
SM-70. The runner drives worker processes for one instance.
SM-71. The viewer renders instance state and sends actions.
SM-72. Instances share no memory, state, journal, or processes.
SM-73. A runner spawns only commands declared by manifest templates.
SM-74. Packages are immutable blake3 bundles; workers fetch and verify them by hash.
SM-75. Different package versions of one app may run side by side.
SM-76. Manifest permissions are granted at install and enforced by the host.
SM-77. Built-in and third-party apps use the same platform API.
SM-78. The platform never special-cases a particular app or agent.
SM-79. An extension is a `files`-kind app under normal app permissions.
SM-80. An extension declares file types; one default opens each type.
SM-81. A layout is data belonging to one tab on one worker; invalid data cannot crash the deck.

### Feature-level system contracts

SM-82. A managed coding agent is a `coding_agent` app instance.
SM-83. Its agent CLI runs in a worker PTY.
SM-84. Running the same CLI manually in a shell is not a managed agent.
SM-85. Changing an agent view never stops or restarts its PTY.
SM-86. Visual agent state derives from structured events, not screen parsing.
SM-87. Approvals are first-class actions; Always scope is agent plus command prefix.
SM-88. File content is worker-resident and streams only as needed.
SM-89. Saving a file writes to the worker; worker-side changes require explicit conflict resolution.
SM-90. A port forward maps a worker port to a deck localhost port.
SM-91. Enabled forwards follow the session across devices.
SM-92. Opening localhost links may auto-forward; browser requests use the session forward.
SM-93. Agent images transfer to the worker, then use an agent-accepted form.
SM-94. Voice transcription lands in the composer for user review before sending.
SM-95. IDE access uses SSH through the Lattice tunnel without open ports or copied keys.
SM-96. SSH access equals terminal power; removing the device revokes it.

### Local control plane

SM-97. One `latticed` and one deck GUI run per data dir.
SM-98. Each holds an exclusive lifetime lock inside its data dir.
SM-99. A duplicate exits with a stable already-running error.
SM-100. Only the key holder serves worker control; a malformed key is never overwritten.
SM-101. The control socket sits beside the node key; peers must share the OS user ID.
SM-102. The control protocol is versioned, bounded, and returns one reply per request.
SM-103. Unknown requests receive an unsupported error; malformed input closes only that connection.
SM-104. The control plane exposes pairing and config, not general remote control.
SM-105. `latticed` reaches `latticed-proc` only through local same-user IPC; `latticed-proc` has no networking or app knowledge.

### Logs

SM-106. Each node writes app, worker, and proc logs under its data dir.
SM-107. `latticed-proc` writes its own proc log because it is a separate process.
SM-108. Each line contains time, level, source, module, and message.
SM-109. Time is UTC RFC 3339 with milliseconds and a `Z` suffix.
SM-110. Log files never contain pairing codes, keys, or payload bytes.
SM-111. A failed log write drops that line; the node continues.
SM-112. Log files rotate and expire under normative limits.

### Core invariants

| Invariant | Enforced by |
|---|---|
| Confidentiality | SM-23, SM-24, SM-30 |
| Worker authority | SM-8 through SM-15, SM-33 through SM-43 |
| Confirmed state | SM-44 through SM-52 |
| Process survival | SM-53 through SM-67 |
| Isolation and permissions | SM-31 through SM-32, SM-72 through SM-76 |
| Explicit failure | SM-65 through SM-67 |
| Local robustness | SM-97 through SM-105 |
| Log safety | SM-106 through SM-112 |

### States and data

| Domain | States or values |
|---|---|
| Instance phase | `starting`, `running`, `degraded`, `failed`, `closing` |
| Agent state | `working`, `waiting`, `idle`, `done`, `error` |
| Forward state | `live`, `off`, `conflict` |
| Log level | `error`, `warn`, `info`, `debug`, `trace` |

| Term | Definition |
|---|---|
| `NodeId` | ed25519 public node identity |
| `Device list` | Signed list of the user's nodes |
| `Worker` | Machine running `latticed-proc` and `latticed` |
| `Deck` | Control-center node that remotely views workers |
| `Workspace` | One folder on one worker with ordered sessions |
| `Session` | Persistent named unit owning tabs, instances, and forwards |
| `Instance` | One running use of an app on one worker |
| `iid` | Worker-assigned instance identifier |
| `Journal` | Per-instance process history owned by `latticed-proc` |
| `Action` | Request from a viewer to a stream owner or runner |
| `Reducer` | Runner function that changes instance state |
| `Delta` | Encoded changes from one committed reducer |
| `Runner` | Worker-side app part that owns process effects |
| `Viewer` | Deck-side app part that renders committed state |
| `Package` | Immutable runner/viewer bundle identified by blake3 hash |
| `Extension` | `files`-kind app that opens declared content types |
| `Pane` | Layout slot bound to one app instance |
| `Clean point` | Journal offset where older output no longer affects state |

| Limit | Value |
|---|---|
| `worker/node.key` | Exactly 32 bytes |
| Worker control socket | `worker/latticed.sock`, mode `0600` |
| `worker/` directory | Mode `0700` |
| Default log level | `info` |
| Log file size | `12 MiB` maximum |
| Log retention | `7` days |
| Default journal budget | `16 MiB` |
| Journal budget range | `144 KiB` to `256 MiB` |
| Processes per journal | `64` maximum |

### Open questions

- TBD: Does the worker materialize reattached instances once for all decks?
- TBD: What happens to persisted panes when a worker reboot loses their instances?
- TBD: How are state versions kept unique if wall time moves backward?
- TBD: Which shared-state actions are allowed while a link is stalled?
- TBD: How are concurrent input and resize requests from multiple decks ordered?
- TBD: What is the agent event schema, capture mechanism, and input channel?
- TBD: Where are Always approvals stored and how are they revoked?
- TBD: Which component owns `lo <file>` requests after the CLI reduction?
- TBD: How are `*.lattice` SSH aliases installed and mobile handoffs transported?
- TBD: How is same-user peer authentication implemented for proc IPC on macOS?
- TBD: What path validation and canonicalization rules apply to workspace folders?
