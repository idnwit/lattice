# WASM runtime host mediation
Status: draft
Owns: host mediation between runner WASM exports, sync publication of instance state, RPC intent routing, and intent responses.
Abstract: this child of [15-wasm-runtime.md](15-wasm-runtime.md) defines how the host turns runner export transactions into committed instance state and RPC responses, including 1.1.0 process events, exact delta commits, journal recovery, and the 1.3.0 async child [15-wasm-runtime-host-async.md](15-wasm-runtime-host-async.md). The WASM ABI contract, invocation order, and failure classes stay in the parent. State tree, delta ops, and canonical encoding follow [../core/04-sync-state.md](../core/04-sync-state.md), replication follows [../core/04-sync-protocol.md](../core/04-sync-protocol.md), and call semantics follow [../core/03-rpc.md](../core/03-rpc.md). Worker host wiring of the 1.3.0 async child is the documented follow-up of WR-4 and fails closed with an explicit unsupported-version error.
## State validation
- WH-1: Before any commit the host validates runner state bytes by decoding the complete root `Node` per WR-31 of the parent.
- WH-2: Invalid, oversized, or schema-rejected state bytes never commit, and no partial or corrupt state reaches sync.
- WH-22: Validation applies byte bounds, schema, and the whole-tree validator registered for the schema version the instance stream serves.
- WH-35: Invalid state encoding, recovery byte mismatch, and post-error mutation are `invalid-encoding` guest-contract failures that fail their transaction and follow the existing failure-count and re-instantiation rules.
- WH-40: In an intent transaction, host failure to commit selected valid state is a host bug outside guest error classes, never charges guest failure counts or causes guest re-instantiation, publishes no partial state, and resets the call without `IntentResult`.
## Runner transactions
| Transaction | Required sequence | Success condition |
|---|---|---|
| initialization | `init` success → one `state` → validation → tip-0 registration | Valid tip-0 state is registered |
| recovery | `load` success → one `state` → validation → equality check | Post-load bytes exactly equal the committed input |
| intent | `intent` result → one `state` → validation → optional `state-delta` → commit or no-commit decision | A valid success or valid no-mutation guest error reaches that outcome |
| process-event | `process-event` result → one `state` → validation → optional `state-delta` → commit or no-commit decision | A valid success or valid no-mutation guest error reaches that outcome |
| journal recovery | `init` in replay mode → retained journal events via `process-event` in replay mode → one `state` → validation → equality or tip-0 decision | Valid exact state is recovered or degraded is recorded |
- WH-3: Initialization is not successful for recovery or trap-budget purposes until valid tip-0 state is registered as the initial committed state.
- WH-4: Recovery succeeds only when post-load `state` bytes exactly equal the committed bytes passed to `load`.
- WH-23: An intent transaction succeeds only after post-intent state validation and the completed commit or no-commit outcome.
- WH-5: Recovery `load` receives only committed state and never init parameters, so needed create input must be encoded inside committed state.
- WH-6: The host never invokes `load` when no committed state exists.
- WH-7: After a failed initialization transaction leaves no committed state, re-instantiation retries `init` and never `load`.
- WH-24: After a failed recovery transaction, re-instantiation retries recovery from the last committed state.
- WH-25: After a failed intent transaction, re-instantiation performs recovery rather than retrying that intent.
- WH-26: Initialization and recovery retries are bounded by `MAX_CONSECUTIVE_RUNNER_FAILURES` of the parent.
- WH-34: A guest error in `init` or `load` fails that transaction before `state` runs.
- WH-43: A start failure after tip-0 registration, including a failed initialization success hook or a failed commit of the `running` directory record, is a host failure outside guest error classes: the host discards the component, charges no guest failure count, retries nothing, removes the instance state stream so its incarnation retires and no committed state remains, and marks the instance `failed`.
## Pre-initial-state window
- WH-27: Tip-0 registration completes before the directory record may enter phase `running`.
- WH-28: The directory record may enter phase `degraded` only after phase `running`.
- WH-29: First observation of `running` or `degraded` therefore means the instance state stream is registered.
- WH-18: Before tip-0 registration the host does not serve the instance state stream, and a deck `hello` is refused per SP-34 of [../core/04-sync-resume.md](../core/04-sync-resume.md).
- WH-19: A placement may render an absent-state placeholder during that window.
- WH-36: An SP-34 refusal before registration is not stream corruption.
- WH-20: When an attachment needs the instance state stream, the deck establishes or refreshes that subscription when the directory phase becomes `running` or `degraded` per ID-19 of [11-instance-directory.md](11-instance-directory.md), SP-8 of [../core/04-sync-protocol.md](../core/04-sync-protocol.md), and SP-60 of [../core/04-sync-resume.md](../core/04-sync-resume.md).
- WH-30: When attachment need and a live phase remain after an SP-34 refusal, the deck creates a fresh subscription.
- WH-31: Replacement-subscription timing is a deck implementation detail.
- WH-21: Viewer `load` is invoked only with validated committed state.
- WH-37: Before initial state exists the host renders a non-app placeholder.
## Intent dispatch
| Wire method and lifecycle condition | Worker host behavior |
|---|---|
| Invalid PM-7 grammar, unavailable method, or no exact application-id plus `iid` match | Reset the one-shot stream as unserved, never invoking a guest |
| Exact match with a payload longer than `MAX_INTENT_BYTES` | Reset the one-shot stream before dispatch, never invoking or charging a guest |
| Exact match, directory phase `running` or `degraded`, and a live serialized WASM-runner component | Dispatch to that one instance as intent, except an action listed in manifest `queries` dispatches to runner `query` per WH-63; `degraded` is live but impaired |
| Exact match with directory phase `starting`, `failed`, or `closing`, a viewer-only or otherwise runnerless instance, or no live component | Reset the one-shot stream as unserved and never queue |
- WH-8: The worker host validates PM-7 grammar and resolves the wire method's application id and `iid` to exactly one instance before dispatch.
- WH-32: The host invokes runner `intent` with only the final action segment and the opaque payload bytes.
- WH-33: Because action semantics are app-owned, a well-formed unknown action reaches the guest and yields the WA-14 guest error.
- WH-42: An over-`MAX_INTENT_BYTES` payload is a caller-side ABI-bound violation, produces no `IntentResult`, and never increments the runner failure count.
- WH-9: After every completed `intent` invocation the host invokes `state` once, in the same serialized order the parent requires.
- WH-10: When a 1.0.0 or empty-delta 1.1.0 transaction succeeds and valid canonical state bytes differ from the last committed bytes, the host commits exactly one delta batch containing one root `set` op with an empty path per SP-43 of [../core/04-sync-state.md](../core/04-sync-state.md), advancing the stream seq once.
- WH-51: In a 1.1.0 intent or process-event transaction whose new state differs, the host invokes `state-delta` once after `state`; zero bytes selects the WH-10 root `set` commit and non-empty bytes must be a canonical op batch per SP-82.
- WH-52: A non-empty `state-delta` commits only when applying its batch to the last committed tree produces exactly the validated new state bytes and the batch fits SP-108; otherwise the transaction fails as `invalid-encoding` with no commit.
- WH-53: A committed `state-delta` batch is the one batch advancing seq once and may use `domain_patch` per [../core/04-sync-state.md](../core/04-sync-state.md); `IntentResult` stays unchanged and still follows WH-39 and WH-14.
- WH-11: State bytes identical to the last committed bytes commit nothing, and the host does not invoke `state-delta` then.
- WH-12: The wholesale root replacement of WH-10 is the v1.0.0 and empty-delta full-state ABI mapping and an explicit wholesale replacement per SP-24 of [../core/04-sync-state.md](../core/04-sync-state.md).
- WH-13: An error result from `intent` permits no observable state mutation.
- WH-38: Differing post-error state bytes are post-error mutation and commit nothing.
## Intent RPC response
- WH-14: The response payload is the canonical postcard enum `IntentResult` with exactly these variants in this order — `0 = ok` carrying no payload, `1 = error(string)` — append-only per [../core/04-sync-state.md](../core/04-sync-state.md), with the error string bounded by `MAX_ERROR_BYTES` of [15-wasm-runtime-wit.md](15-wasm-runtime-wit.md).
| Intent transaction outcome | One-shot wire outcome |
|---|---|
| Valid success with changed valid state committed | `IntentResult::ok` |
| Valid success with unchanged valid state | `IntentResult::ok` |
| Valid guest error with unchanged valid state | `IntentResult::error` carrying that error string |
| Trap, invalid encoding, or post-error mutation | Reset without `IntentResult` |
| Host failure to commit selected valid state | Reset without `IntentResult`; host bug outside guest error classes |
- WH-15: The host sends `IntentResult` only after the transaction outcome in the table is known.
- WH-39: When commit is selected, the host completes the WH-10 commit before sending `IntentResult::ok`.
- WH-41: Caller cancellation by reset or close before the response never rolls back an already-dispatched intent transaction or commit; it only suppresses the caller-visible `IntentResult`.
- WH-16: An intent call is a one-shot call carrying exactly one response frame per [../core/03-rpc.md](../core/03-rpc.md), and viewer actions receive no correlated callback except 1.1.0 read-only queries via `query-result`.
- WH-17: App specs reference `IntentResult` for their intent methods rather than defining per-method response enums.
- WH-44: `IntentResult::ok` may arrive at the deck before the delta carrying its commit, because the call and the state stream are different streams.
- WH-45: The deck acknowledges `IntentResult::ok` without waiting for that delta, and shown state still comes only from the replica.
## Deck intent queue
WR-47 of [15-wasm-runtime.md](15-wasm-runtime.md) keeps one intent call in flight per instance; this section bounds the intents waiting behind it.
| Constant | Meaning | Value |
|---|---|---|
| `DECK_INTENT_QUEUE_LEN` | max intents of one instance waiting behind its in-flight call | code const |
- WH-46: Waiting intents of one instance are sent in FIFO order, one after each response or reset.
- WH-47: At most `DECK_INTENT_QUEUE_LEN` intents wait per instance.
- WH-48: An intent arriving at a full queue is refused and never sent, and the UI layer reports the refusal.
- WH-49: The deck never retries a refused, reset, or failed intent.
- WH-50: Dropping an instance's viewer attachment discards its waiting intents unsent.
## App query dispatch
- WH-63: A one-shot `app.<app-id>.<iid>.<action>` call whose action appears in the manifest `queries` list and matches the dispatch table runs runner `query` with the final action segment and payload instead of `intent`.
- WH-64: The host invokes `query` once; `ok(bytes)` is the exact app-owned response payload, `error(string)` resets the call without response, then the host invokes `state` once and requires bytes identical to the last committed state.
- WH-65: Differing post-query state bytes are `invalid-encoding` and fail the transaction with no commit; process host calls and `finish` during a query never execute and their effects are discarded.
- WH-66: Query transactions never commit state or advance the stream seq, and response bytes over `MAX_QUERY_RESPONSE_BYTES` of [15-wasm-runtime-wit.md](15-wasm-runtime-wit.md) fail as `invalid-encoding`.
- WH-67: A granted 1.1.0 viewer host call `query(method, payload)` queues one read-only query with payload at most `MAX_INTENT_BYTES`; at most one query is pending per viewer, and another host call returns an error without queueing.
- WH-68: The deck host sends a queued query as a one-shot call with the app wire method, delivers its result through viewer `query-result(method, response)`, and invokes `render`; a reset or failed call delivers none.
- WH-69: A failed `query` export increments the runner failure count once per WR-53 and triggers recovery per WH-25, and a failed `query-result` export follows viewer failure policy.
## Process events and journal recovery
- WH-54: The host queues intents and journal process events in one per-instance FIFO bounded by `PROC_HOST_QUEUE_LEN`; a full queue resets a new intent as unserved, and process events pause journal reads.
- WH-55: The host invokes `process-event` once per delivered event and then `state` once, using the same validation, failure-count, and commit rules as an intent transaction; output, resize, and exit events never bypass runner state.
- WH-56: Process host calls during `init`, `intent`, or `process-event` are recorded in call order as transaction effects; replay mode maps each `spawn(template)` call to the next daemon process table record in ascending `proc` order, returns that record's `ProcRef` only when the template name matches, drops write, resize, and signal effects, and records `finish` without executing it.
- WH-57: On a successful live transaction the host executes recorded process effects in call order after state commit; failed transactions discard them; on replay the host applies a recorded `finish` only after recovered state validates and registers; a committed live or replay `finish` transitions the instance to `closing` under PR-58 of [03-process.md](03-process.md).
- WH-58: For a 1.1.0 process-using instance with a surviving journal, recovery instantiates a fresh runner, invokes `init` with zero params in replay mode, maps daemon process table records, replays only retained records whose `(proc, epoch)` matches a table record in `seq` order through `process-event`, and invokes `state` once before any live export.
- WH-59: Journal recovery with committed state inside a live owner is exact and `running` only when `start_off = 0`, no `Gap` occurs, every table record is mapped, and recovered state bytes equal committed bytes, keeping the stream incarnation per PR-38; without committed state exact replay registers tip 0 under a fresh incarnation.
- WH-60: A valid replay with `start_off > 0` or a `Gap` registers `running` first and transitions to `degraded` only after that directory commit per WH-28, while a trap, invalid state, unmapped process table record, template mismatch, or recovered bytes differing from committed state becomes `failed` per PR-56 of [03-process.md](03-process.md), never fabricating state.
- WH-61: A failed `process-event` or `state-delta` export increments the runner failure count once per failed transaction per WR-53 and WR-70, commits nothing, discards effects, and triggers recovery per WH-25.
- WH-62: After a successful 1.1.0 viewer `load`, and whenever resolved settings snapshot bytes change, the host invokes `settings-changed` and then `render` per WR-63 and WR-65; a failed call follows viewer failure policy.
- WH-70: During a query the host routes process host calls through a discard-mode transaction whose calls reserve `ProcRef`s and return results without executing daemon effects, and the host aborts that transaction after the query export so every recorded effect and reservation is discarded.

## fs-host mediation
- WH-71: The host validates each `fs-host` path as a `RelPath` of [04-fs.md](04-fs.md); invalid paths return `denied` without calling the FS port.
- WH-72: `fs-host` calls are allowed during runner `init`, `load`, `intent`, `process-event`, and read-only `query`; calls during `state` or `state-delta` return `denied`.
- WH-73: A runner with no project binding has no implicit project, and every `fs-host` call returns `denied` without using worker cwd per FS-6.
- WH-74: `fs-host` reads are synchronous, read-only, and unrecorded; `query` executes reads directly, and its discard transaction still discards only process effects per WH-65 and WH-70.
- WH-75: The worker FS port enforces declared `fs-read` resource prefixes, the bound project root, FS-28 and FS-29 denials, and symlink and root-swap confinement on every call, returning `denied` on refusal.
- WH-76: The worker FS port returns entries sorted by `name` with `truncated` at `DIR_LISTING_MAX_ENTRIES`, and fails `read-text` with `too-large` above `TEXT_READ_MAX_BYTES`.
- WH-77: The engine maps an over-bound host read-text result to `too-large`, while typed host listings are bounded and ordered by construction.
- WH-78: An `fs-host` error is returned to the guest as a typed `fs-error` result and never charges the runner failure count or triggers recovery.

## Open questions
- TBD: should a transient host-side start failure per WH-43 leave a scoped instance `failed` until its package changes per PP-52 of [12-package-provisioning.md](12-package-provisioning.md), or should reconciliation retry it?
