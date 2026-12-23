# PoC decision questions

Status: draft
Owns: unresolved product and contract decisions that block the R1–R6 PoC path.

This file is a decision queue, not a normative behavior spec. When a question is answered, move the decision into the owning spec and mark the question here as resolved or remove it.

## Verdict

The current documents are not yet sufficient to start the complete PoC without violating spec-first development.

The core direction is coherent: transport, RPC, sync, UI, app runtime, then PoC. However, several contract-level decisions are missing or contradictory. The largest blockers are the transport design source of truth, pairing format, workspace state ownership, WASM host ABI, RPC method registry, demo-app scope, and PoC operations/restart scope.

## How to use this queue

1. Answer groups in order.
2. The recommendation is a starting proposal, not a decision.
3. After each answer, update the owning spec before implementation.
4. Do not treat post-PoC app questions as blockers for R1–R6 unless explicitly pulled forward.

## Group 1 — Transport and security

### T1. Which transport design is normative, and what anti-DoS profile is in v1?

Context: `specs/core/01-connectivity.md` now owns Noise-protected control metadata, while `docs/architecture/15-link.md` and `16-link-handshake.md` describe the older fuller WireGuard-style design with `mac1`, `mac2`, cookies, trusted tags, handshake budgets, and PeerAddr allocation.

Options:

- A: Core specs win; use the simple Noise profile for the PoC and port only required security invariants.
- B: Port the full architecture anti-DoS design into the specs before implementation.
- C: Core specs own semantics; architecture owns mandatory anti-DoS mechanics.

Recommendation: A for the PoC, with explicit rate limits, bounded half-open sessions, replay protection, and a follow-up hardening milestone.

Decision: Core specs are normative. The PoC uses the simple Noise profile with rate limits, bounded half-open sessions, replay protection, and later anti-DoS hardening.

### T2. How should hole punching be implemented?

Context: the former `hole-punching` library emitted separate unauthenticated probe datagrams. The spec says ping is the punch, no separate probe type exists, and unauthenticated control bytes must not change state.

Options:

- A: Rewrite punching around authenticated `PING`/`PONG`/`ADDR_EXCHANGE`; repurpose or remove the former probe engine.
- B: Keep the probe engine but wrap probe records inside authenticated Noise control data.
- C: Change the spec to allow unauthenticated probes.

Recommendation: A.

Decision: Generalize the data classification: metadata/control records are Noise-encrypted and authenticated, while upper-layer data payload remains raw opaque ciphertext owned by the upper layer. Hole-punching metadata therefore uses authenticated control records rather than unauthenticated probes.

### T3. May Noise control sessions exist with unpinned peers, and how strict is key validation?

Context: the system model says nodes connect only to pinned peers, while the connectivity spec currently validates identity binding but does not say whether an unpinned peer may complete a Noise session. Ed25519-to-X25519 conversion also needs strict canonical-key validation.

Options:

- A: Reject unpinned peers after Noise identity validation; require canonical conversion validation.
- B: Allow Noise sessions with unpinned peers but rely on QUIC TLS to reject them.
- C: Leave policy implementation-defined.

Recommendation: A.

Decision: Reject unpinned peers after Noise identity validation and require strict canonical key conversion validation.

### T4. Which QUIC integration style should the reliable transport use?

Context: the reliable spec mentions `quinn` with a custom `AsyncUdpSocket`, while the repository architecture strongly favors sans-IO cores and one owner loop.

Options:

- A: Use `quinn-proto` inside the transport owner loop.
- B: Use async `quinn` with a custom socket.
- C: Prototype with `quinn`, then reassess.

Recommendation: A.

Decision: Use `quinn-proto` inside the transport owner loop.

## Group 2 — Pairing, identity, and configuration

### P1. Which pairing model is canonical?

Context: the system model specifies two manual copies and pin-before-packets. Architecture decision D66 describes a worker-issued one-time pair-key flow. These are different trust and UX models.

Options:

- A: Keep the two-manual-copy model in the system model for the PoC.
- B: Adopt D66 worker-issued pair-key pairing and update the spec.
- C: Support both.

Recommendation: A for the first PoC because it needs no in-band pairing protocol; reconsider D66 as a later UX improvement.

Decision: Keep the two-manual-copy system-model pairing flow for the PoC.

### P2. What is the connect-info encoding?

Context: pairing requires copying worker contact information, but no spec defines its encoding or exact fields.

Options:

- A: Versioned JSON text containing `peer_id`, chains, and optional metadata.
- B: Compact base64-encoded binary/postcard payload.
- C: Separate CLI flags instead of one pasteable payload.

Recommendation: A for debuggability and forward compatibility.

Decision: Use a versioned JSON payload for pairing copy data.

### P3. Where does the pinned-peer set persist?

Options:

- A: Machine-managed file in the node data directory.
- B: User-editable `config.toml`.
- C: Platform keychain or OS-specific store.

Recommendation: A, with config only for bootstrap settings.

Decision: Persist the pinned-peer set in `config.toml`.

### P4. What pairing UX is required for the first PoC?

Options:

- A: CLI/manual copy flow plus minimal deck paste form.
- B: Full deck pairing screens, error copy, and revocation UX.
- C: CLI-only test harness without product UI.

Recommendation: A.

Decision: The first PoC uses the CLI/manual copy flow plus a minimal paste surface on the deck.

Updated: deck-product pairing is the add-worker surface of [specs/ui/09-add-worker.md](specs/ui/09-add-worker.md); the CLI flow remains for CLI setup.

### P5. How do pairing config changes take effect?

Decision: `lattice pair add` writes `config.toml` atomically before any runtime effect, and pins apply at the next node start; the CLI warns that a restart is required when the node may already be running. No live reload or control socket exists in the PoC; live reload may be added later as a separate UX enhancement.

Updated: a deck-product add-worker validates and pins live without a deck restart per [PAIR-49 to PAIR-52](specs/core/07-pairing.md) and AW-9 of [specs/ui/09-add-worker.md](specs/ui/09-add-worker.md).

Updated: a worker opens a one-time invite and the deck uses it, so both save each other live at their first connection, per [PAIR-60 to PAIR-75](specs/core/07-pairing-invite.md).

### P6. Where do node role, chains, and the data dir come from?

Decision: `[node] role` in `config.toml` decides worker or deck; `[node] chains` holds the worker's advertised bare chains and `lattice pair` embeds the local peer id when emitting `peer_id@chain` entries. The data dir defaults to the platform-conventional location (`$XDG_DATA_HOME/lattice` or `~/.local/share/lattice` on Linux, `~/Library/Application Support/lattice` on macOS) with a `LATTICE_DATA_DIR` override.

### P7. How is the identity key lifecycle handled?

Decision: the key is auto-created on first use with owner-only permissions; a corrupt or malformed key fails explicitly and is never silently regenerated.

### P8. What validation and output details close the pairing contract?

Decision: self-pairing is rejected; re-pairing updates name and addresses while preserving the pin, with runtime application startup-only. Printable names reject control characters and leading/trailing whitespace rather than trimming; empty or absent is valid, maximum 64 characters. `lattice pair` emits compact JSON in fixed field order `version`, `peer_id`, optional `name`, `addresses`, plus one newline; unknown payload fields are ignored and the payload size is bounded. The CLI binary is `lattice` regardless of crate name. Error classes are stable and concise: `pair.*` validation classes plus `config.parse`, `config.duplicate`, `config.io`, `identity.io`, `identity.corrupt`. Deck paste-surface error presentation remains open post-PoC.

The normative form of P5–P8 lives in `docs/specs/core/07-pairing.md`; this group only records the decisions.

## Group 3 — RPC and sync contracts

### R1. Where is the platform RPC method registry owned?

Context: the RPC spec owns channel ids, but method names for pairing, node control, process, fs, kv, settings, provisioning, and app actions are not registered anywhere.

Options:

- A: Extend `03-rpc.md` with a central method namespace index; capability specs own detailed semantics.
- B: Create a separate platform-methods spec.
- C: Let each capability spec define methods independently without a central index.

Recommendation: A.

Decision: Use a separate platform-methods spec. It is `docs/specs/app_sdk/13-platform-methods.md` for platform capability namespaces.

### R2. Is domain-type version negotiation needed in v1?

Context: sync currently treats unknown or unsupported domain types as corruption leading to desync and resync.

Options:

- A: No negotiation in v1; incompatible versions desync and resync.
- B: Add explicit version negotiation before app runtime work.

Recommendation: A.

Decision: v1 has no domain-type version negotiation; unsupported versions desync and resync.

## Group 4 — UI, WASM, and workspace model

### U1. How should the R4 WASM-generated UI demo be handled before the full runtime exists?

Context: R4 requires a WASM-generated UI demo, but the WASM runtime is R5 and no spec defines the guest ABI.

Options:

- A: Write a minimal WASM host ABI spec and pull a narrow runtime slice into R4.
- B: Make the R4 demo native behind the same boundary and move WASM execution entirely to R5.
- C: Merge the WASM demo milestone into R5.

Recommendation: A if WASM-generated UI must remain a roadmap goal; otherwise B is simpler.

Decision: Write a minimal WASM host ABI contract and pull a narrow runtime slice into R4.

### U2. Who owns workspace/session/tab/pane state, and what is the minimal PoC scope?

Context: UI specs assume workspace state is confirmed shared state, but no spec defines the records, stream name, actions, or owner.

Options:

- A: Worker-owned shared workspace state; minimal PoC scope is one worker, one session, one tab, one pane.
- B: Worker-owned shared state; full workspace model before PoC.
- C: Deck-local workspace state for PoC.

Recommendation: A.

Decision: Workspace state is worker-owned shared state; the PoC scope is one worker, one session, one tab, and one pane while keeping the schema extensible.

### U3. Where should the workspace contract live?

Options:

- A: A new core spec because workspace is product-wide shared state.
- B: A new app-sdk/platform spec because apps bind into panes and surfaces.
- C: Keep it in UI specs.

Recommendation: B, unless workspace actions become a core node primitive rather than an app-platform concern.

Decision: The workspace contract lives in the app SDK as `docs/specs/app_sdk/14-workspace.md`.

### U4. What WASM ABI style should the SDK use?

Options:

- A: Minimal exported functions plus length-delimited memory envelopes.
- B: WASI component model / WIT.
- C: Decide after runtime prototype.

Recommendation: A for the first runtime because it is small, deterministic, and easy to test; keep WIT as a later evolution.

Decision: Use the WASI component model / WIT for the first WASM runtime and SDK ABI.

## Group 5 — PoC scope, operations, and restart behavior

### O1. What is the R6 demo app?

Options:

- A: Built-in worker-mode demo app using only view tree, input, sync state, and package provisioning.
- B: Built-in pane-mode demo app plus a default project seed.
- C: Test-only package not shipped as built-in.
- D: Reuse the R4/R5 demo without defining additional behavior.

Recommendation: A, because it avoids pulling project lifecycle, process spawning, fs, kv, and settings into the first PoC.

Decision: Use a built-in worker-mode demo app limited to view tree, input, sync state, and package provisioning.

### O2. What install/config/deck-platform scope is required for R6?

Options:

- A: Manual local development setup with documented config files.
- B: Minimal installer for binaries only, no services or updater.
- C: Installer plus user services and update flow.

Additional platform choice: macOS deck only, Linux development deck, or both.

Recommendation: manual local setup first; macOS deck only if the PoC is product-shaped, Linux development harness if the goal is fast platform iteration.

Decision: Use manual development setup through Docker Compose. Build artifacts are produced in the host `target/` tree, that tree is mounted into the compose nodes, and the relay, worker, and Linux deck harness run as compose services. The Linux deck may be screenshot-tested when GUI verification is needed.

Amended 2026-12-13 (owner): the deck UI is GPUI, not NSH ([architecture/decisions.md](architecture/decisions.md), D67). Deck targets are macOS and Linux desktop first. The GPUI deck binary `bins/deck` replaced the NSH harness in R4.

### O3. What logging scope is required for R6?

Options:

- A: Local structured logs only; defer remote retrieval.
- B: Minimal remote retrieval through CLI/RPC.
- C: Deck log viewer in the PoC.

Recommendation: A for R6, with an explicit roadmap/spec note because the system model currently requires remote worker-log retrieval eventually.

Decision: R6 requires local structured logs only; remote retrieval and deck log viewing are deferred.

### O4. Which restarts must R6 prove, and may demo app state reset?

Options:

- A: Prove deck, `latticed`, and relay restarts; demo state may reset but resync must be correct.
- B: Also prove `latticed-proc` restart and worker reboot.
- C: Only prove network reconnect, not process restarts.

Recommendation: A. Do not pull process survival into R6 if the demo app does not spawn processes.

Decision: R6 proves deck, `latticed`, and relay restarts. Demo state may reset, but resync must remain correct and must not corrupt sessions or replicas.

## Group 6 — Post-PoC apps, deferred

These questions do not block starting R1–R6 but must be answered before the corresponding milestone.

### A1. Worker stats scope

What metrics are required, what retention is required, and is the first version live-only? Recommendation: worker singleton, CPU/memory/load/uptime/process count, live plus since-boot counters first.

Decision: TBD

### A2. File manager first slice and project lifecycle owner

Is the first slice read-only browsing plus text/markdown viewing, or does it include mutations? Who owns project creation — deck UI, CLI, config seed, or worker RPC? Recommendation: read-only first, with a minimal worker-RPC project lifecycle spec.

Decision: TBD

### A3. Terminal compatibility and recovery contract

What VT subset is v1, and what exactly survives runner, `latticed`, `latticed-proc`, and worker restarts? Recommendation: write an explicit terminal restart matrix and feature subset before R9.

Decision: TBD

### A4. Priority after terminal

Should coding agent, port forwarding, or operations hardening come next? Recommendation: decide after R9 based on which product path is most valuable; neither coding-agent nor port-forwarding specs are implementation-ready today.

Decision: TBD

## Documentation cleanup required independent of answers

1. Resolved: the archived pre-greenfield architecture documents are marked non-normative historical reference; still-valid decisions move into current specs as milestones land.
2. Remove or fix references to deleted `docs/specs/features/*` documents.
3. Reconcile architecture decision D66 with the system-model pairing contract.
4. Align active contract crates with the current specs as implementation reaches them.
5. Register sync/log/tty channel rows and platform method names before dependent implementation.

## Details intentionally left to implementation

- Exact byte encodings and postcard schemas after the owning contract exists.
- Numeric values marked `code const`.
- Channel-id numeric assignment, subject to lowest-free-id rules.
- Concrete storage formats after persistence ownership is decided.
- WASM engine selection and resource-limit implementation.
- Demo app visual details after its mode and capability scope are decided.
