# `lattice-hybrid-engine`

Node-wide sans-IO hybrid peer-link engine.

## Responsibilities

- Peer trust pins, externally supplied chain sets and per-peer runtime state.
- Noise_IK control-session bootstrap, simultaneous-initiation tie-break, bounded initiation retry, session-index routing and encrypted `CONFIRM` records.
- Outer connectivity classification: `INIT`/`RESP`/`DATA`/`UNKNOWN_INDEX` control frames below the fixed payload bit, opaque upper-layer payload at or above it.
- Encrypted per-chain ping/pong: latency measurement, NAT keepalive and punch probe in one frame (CX-6), same-chain pong answers (CX-7), monotonic saturating-nanosecond timestamps (CX-55).
- Per-chain liveness and smoothed-RTT measurement, direct-chain down detection and relay fallback (CX-23), RTT path selection with margin and holddown hysteresis (CX-8, CX-21).
- Per-peer connection states `Connecting`/`Up`/`Stalled`/`Lost` driven by confirmed traffic (CX-9), published only on transitions.
- Worker registration at the configured relay, independent of peer initiation (CX-62). `HybridEngine::without_relay` never registers (PAIR-39).
- Relayed chains at any number of relays, with no relay setting on the client side (CX-72).
- Binary addr-exchange over the authenticated session: exact-parsing private codec, bounded to `MAX_ADDR_CHAINS` (16), with own chains built from caller-supplied local addresses, the relay-observed external endpoint (CX-30) and the relayed chain at the configured relay.
- Runtime-learned direct candidates, client addresses seen through a relay (CX-30), authenticated hole punching where the encrypted ping is the punch, and the `punching` direct-chain state.
- Deterministic chain failover during initiation: later viable chains are tried in order when earlier ones exhaust their bounded retry budget.
- Silent-drop UDP send semantics and upward peer state.
- Sans-IO inputs/outputs: datagrams, send failures, timers, network changes, local-address inputs.

## Not responsible for

- Sockets, tasks, threads, clocks or any real I/O.
- QUIC and upper-layer stream logic.
- Choosing a relay for a peer: the chain names it. A node registers at one relay only.
- OS interface enumeration: local addresses arrive only as contract inputs.
- OS entropy. Handshake entropy is injected by the caller.

## Quick start

```rust
use lattice_hybrid_engine::{HybridConfig, HybridEngine, HybridEntropy, HybridOutput, PAYLOAD_BIT};
use lattice_identity::NodeKey;
use lattice_link_contract::{Chain, PeerState};
use std::net::SocketAddr;

use std::time::Duration;

let relay: SocketAddr = "127.0.0.1:7400".parse().unwrap();
let mut draws = 0u8;
let entropy = move || {
    // Tests inject deterministic seeds; production injects `Entropy::Os` — the engine never reads the OS itself.
    draws = draws.wrapping_add(1);
    HybridEntropy::seeded([draws; 32], 1, u32::from(draws))
};
let mut engine = HybridEngine::from_key(NodeKey::from_seed([1; 32]), HybridConfig { relay }, entropy);

// Initiation is implicit in pin plus chains; payload carries the fixed CX-52 payload bit.
let peer = NodeKey::from_seed([2; 32]).node_id();
let direct: SocketAddr = "192.0.2.1:9000".parse().unwrap();
engine.pin(Duration::ZERO, peer).unwrap();
engine.add_chains(Duration::ZERO, peer, &[Chain::direct(direct)]).unwrap();
assert_eq!(engine.state(peer), Some(PeerState::Connecting));

// The first transmit is a tagged Noise INIT; statuses may precede it in the output queue.
let mut initiated = false;
while let Some(output) = engine.poll_output() {
    initiated |= matches!(output, HybridOutput::Transmit(_));
}
assert!(initiated);

// Before the Noise session is established this is ordinary UDP loss.
engine.send_payload(Duration::ZERO, peer, &[PAYLOAD_BIT, 1]);
assert!(engine.poll_output().is_none());
```

## Design

Key types, all re-exported flat from the crate root:

- `HybridEngine` — the sans-IO core. It composes `RelayRegistration` and `NoiseControl`. Hole punching uses no separate library and no plaintext probe: the authenticated encrypted ping is the punch, so there is no hole-punching wire format at all.
- `HybridConfig` — the relay a worker registers at. Ping/selection timing constants (`PING_INTERVAL`, `PONG_TIMEOUT`, `RTT_SAMPLES`, `RTT_MARGIN`, `SWITCH_HOLDDOWN`, `FRESH_WINDOW`, `STALL_THRESHOLD`, `LOST_TIMEOUT`, `SESSION_STALE`) are crate-internal code consts per spec, documented in the sections below.
- `HybridInput` / `HybridOutput` — the complete sans-IO event surface.
- `HybridEntropy` — per-handshake Noise entropy, boot id and session-index candidate injected by the caller (`os` for production CSPRNG fill, `seeded` for deterministic tests).
- `TAG_INIT`, `TAG_RESP`, `TAG_DATA`, `TAG_UNKNOWN_INDEX`, `PAYLOAD_BIT`, `MAX_CONTROL_DATAGRAM` — outer wire classifier constants.

The constructor is `from_key(key, config, entropy)`; `NodeKey::from_seed` is the identity import primitive callers build keys with. The same node key signs relay registrations and Noise static keys. `entropy` is called once per handshake; production supplies fresh randomness through caller-owned `Entropy::Os`, boot ids and session-index candidates, while deterministic tests supply distinct seeded values.

Hello session indexes use `allocate_session_index` with the peer's previous index. Because uniqueness is only per-peer (CX-53), inbound routing keys the table by `(session_index, authenticated route)`, and because two peers can still collide on one exact key — most realistically two nodes behind one shared external endpoint — each key holds the set of every peer whose session bootstrapped on it, so neither insertion nor teardown of one colliding peer ever erases another's routing evidence.

Wire behavior:

- The first byte classifies a datagram. `PAYLOAD_BIT` (`0x40`) set means opaque upper-layer payload. Below that bit only exact-shape `INIT`, `RESP`, indexed `DATA`, and `UNKNOWN_INDEX` are control frames; reserved and malformed control bytes drop silently.
- Pairing (`docs/specs/core/07-pairing-invite.md`): `Invite` sets or clears the one secret; `PairWith` makes every handshake to a peer carry a secret and a name. An `INIT` from an unpinned peer is admitted only with the open secret; the engine pins it and emits `Paired`. The first such peer holds the invite; clearing it first unpins that peer. A handshake with a secret replaces a live session, and its answer emits `Proved`. Noise reads for unknown sources are also capped at 64 per one-second window in total (CX-79); sources of live sessions are exempt.
- Inbound `INIT` is Noise-authenticated before admission. The hello identity must be an installed pinned peer satisfying CX-44, or prove the invite's secret, but its arrival route need not match a previously installed chain (CX-42, CX-56). The responder answers on the arrival route (CX-25). A direct source becomes a learned direct chain; a client address at a relay becomes the peer's client route, which the responder never dials. Replayed init bytes are answered idempotently from the cached response or dropped; they never reset a live session.
- Handshake limits are per source route (CX-79): eight frames per one-second window. Sources of pinned peers always have a window; unknown sources share 64 windows, and the oldest gives way, so a flood never locks a new source out. A flood from many spoofed sources therefore still costs one Noise read per source and window.
- Simultaneous initiation uses the CX-39 tie-break: the session initiated by the bytewise lower `NodeId` wins. Initiation retransmits the same Noise frame at a bounded five-attempt/250 ms budget. A malformed or forged `RESP` consumes the Noise handshake irreversibly (CX-45), but it does not end the connecting stint: a bounded number of fresh initiations — each a new Noise handshake with a new session index — is scheduled on the handshake-retry cadence, capped at 4 restarts per stint so a persistent forger cannot cause unbounded Noise work; the budget resets when a session installs or the network changes, and beyond it only a real CX-57 trigger retries.
- Both sides send encrypted `CONFIRM` as control record counter zero after Noise establishment. Any authenticated record of the session confirms it, so a lost `CONFIRM` never leaves payload gated; the receiver echoes `CONFIRM` once on that false-to-true transition. An unconfirmed session retransmits a freshly sealed `CONFIRM` on the ping cadence, bounded at 16 per session (CX-35). Payload is emitted upward only after a session exists, is confirmed, and the payload arrives on a live route of that peer.
- `DATA` carries `session_index` in big-endian. Because indexes are unique only per peer (CX-53), one index can collide across two peers whose chains both match the receive route — for example after a malicious cross-peer endpoint claim. Inbound records are therefore tried against every plausible owner in best-evidence order (exact `(index, route)` bootstrap key, then a cross-route scan): a failed AEAD open mutates nothing, and only the true owner's keys can open the frame, so collisions never misdeliver. Unknown indexes get a bounded `UNKNOWN_INDEX` echo (one in eight per route, with route accounting capped at 256 routes and echo sources evicted after 60 s unseen); receiving `UNKNOWN_INDEX` changes no state.
- Outbound upper payload is passed through unchanged only when nonempty with `PAYLOAD_BIT` already set, at most `MAX_DATAGRAM`, and a session is established. Otherwise it drops silently.

Ping, measurement and selection:

- One authenticated `PING` per `PING_INTERVAL` (1 s) per chain per peer once a control session exists; the ping is simultaneously the NAT keepalive, the hole-punch probe (CX-6), and the proof of a relayed chain. Every chain with a route is pinged. Ping timestamps encode saturating monotonic nanoseconds and are opaque to the echoing peer (CX-55, CX-20). A pong is answered on the route its ping arrived on, echoing sequence and timestamp exactly (CX-7); only pongs whose sequence is still pending on the arrival chain confirm a round-trip sample. Smoothed RTT is the minimum of the last `RTT_SAMPLES` (8) samples (CX-21).
- Any authenticated control record on any chain counts as confirmed peer traffic (CX-9) and proves receive-direction liveness on that chain. A direct chain is `up` exactly while authenticated traffic arrived within `PONG_TIMEOUT` (5 s) (CX-23), `punching` while an addr-exchange punching attempt is younger than `PONG_TIMEOUT` without authenticated traffic yet, and `down` otherwise. A relayed chain is usable on the same evidence (CX-28); a `RESP` through a relay counts as the first one.
- Selection picks the lowest smoothed RTT among up/usable chains (CX-8). Chains with RTT samples always rank ahead of unsampled chains, and among unsampled chains relayed ranks ahead of direct — deterministic conservative bootstrap behavior preferring the relay while a direct chain is unproven. A switch requires an improvement beyond `RTT_MARGIN` (20 ms) and `SWITCH_HOLDDOWN` (5 s) since the last switch (CX-21); an unsampled selected chain treats any sampled candidate as unboundedly better, and two unsampled chains never switch because no improvement is measurable. Fallback when the selected chain leaves the candidate set is immediate, without margin or holddown (CX-23). Outbound payload uses the selected chain only; before selection it is ordinary UDP loss (CX-26), and `path` reports nothing before selection.
- Peer states: `Connecting` before the first confirmed traffic, `Up` once confirmed, `Stalled` when the selected chain's consecutive pong misses pass `STALL_THRESHOLD` (3) while other authenticated traffic still flows within `FRESH_WINDOW` (3 s) and the chain is not dead, `Lost` after `LOST_TIMEOUT` (15 s) without confirmed traffic or when no viable chain exists. Viability is deliberately the bootstrap property — an effective direct chain (unproven counts, CX-58: initiation-viable though not selection-usable) or a relayed chain at any relay — because handshake, ping and probe traffic can flow on it; strict CX-28 usability gates selection, never the attempt. The spec's "no usable chain" loss condition is read as this same initiation-viability for both bootstrap and established peers: an established peer whose direct chains merely went down keeps initiation-viable connectivity and is instead lost by the `LOST_TIMEOUT` rule — the least surprising reading, because punching traffic can revive unproven chains at any time. Status publishes only on transitions. Timeout-`Lost` is sticky within one chain set (CX-57) and exits only on fresh initiation triggers: outbound send, chain installation, network change, or inbound authenticated control. A fresh initiation for a `lost` peer restarts the connecting clock and drops stale confirmed-traffic evidence, so the peer visibly re-enters `Connecting`; initiation is also restarted once an installed session passes `SESSION_STALE` silence (5 s, CX-69), because a rebooted peer cannot answer its keys. For a peer not yet `lost` this staleness path is admission-only and preserves presentation evidence; the stale session serves pings until the new handshake replaces it. Fresh authenticated traffic on the surviving session re-confirms the peer on its own. Inbound control records of one session are accepted on every effective chain of their peer, since records legitimately arrive on every measured chain.
- A peer with externally supplied chains is initiated again every 5 s while it has no session or its session passed `SESSION_STALE` (CX-69, CX-81). Such a redial leaves a `lost` peer `lost` until it answers. No wake, address change, or restart needs detecting (CX-80).
- `deadline` aggregates the registration deadline, handshake retry/expiry, per-chain ping cadence and pong expiry, direct-chain down transitions, freshness/stall/lost transitions and the switch holddown — monotonic caller time only, and only deadlines that would still cause a change, so fired deadlines never busy-loop.

## Relay routes

A relayed route is the relay address plus one of two names: the worker tag, when this node is the client, or the client address, when this node is the registered worker. A dialled chain goes by tag. A worker answers a client at the address of its newest record (CX-78), so a client keeps its session when its address changes. When two workers dialled each other through one relay, both names work: the lower `NodeId` sends by tag and the higher one by address, so routes never swap back and forth.

Only the configured relay and the relays named by a peer's chains may open a relayed route. A relayed payload is delivered only when exactly one pinned confirmed peer has a session on that route (CX-67).

Registration (with `from_key`) is queued at construction and driven by caller timers; a network change sends it at once. It never initiates a peer session. A datagram to a worker that is not registered yet is lost, and handshake retries and redials cover it.

Invariants: every byte in or out passes through `HybridOutput::Transmit`/`HybridInput::Datagram`; the engine never touches I/O, OS entropy, or a clock. Time is the caller-supplied monotonic `Duration` passed to operations and timer/network inputs.

Addr-exchange, learned candidates and punching (phase 2b):

- Addr-exchange is a control record whose payload is a private binary codec: one count byte, then exact-shape entries (one tag byte for ip4/ip6 × direct/relayed, address bytes, big-endian port). Parsing is exact — wrong count beyond `MAX_ADDR_CHAINS` (16), unknown tags, truncation or trailing bytes reject the whole record — and the codec applies only after Noise authentication and replay checks pass (CX-19).
- Own chains are the caller-supplied local interface addresses (contract input only; the engine never enumerates OS interfaces), plus the observed external endpoint adopted from relay registration (CX-30), plus the relayed chain at the configured relay while registration is live — deduplicated and bounded.
- Sending follows CX-24: on the ping cadence until a direct chain first comes up, re-sent when the own-chains set changes (local-address input, network change, relay registration) or when a previously-up direct chain dies — tracked per chain, so one death re-sends even while sibling direct chains stay up. The record travels on the selected chain when one exists, else on the session's bootstrap route.
- Applying a record replaces the peer's runtime-learned set wholesale, layered over the external set with dedupe by endpoint elements including the relay marker (CX-29, CX-47) — with one safety exception: direct endpoints with fresh authenticated traffic, and direct or dialled relayed chains carrying the live session, survive replacement, so a transiently empty or incomplete advertisement (for example while the sender's relay registration is down and it has no external candidates) can never amputate proven-working connectivity. The spec does not prescribe replace-versus-merge semantics; this retention rule is the engine's answer to the otherwise self-destructive edge. Only a genuinely new direct endpoint enters `punching` — re-applying an unchanged endpoint never re-punches (CX-24) — and measurement of chains that left the effective set is pruned. Learned chains participate in measurement, selection, initiation viability and inbound route matching exactly like external ones, but external `add_chains` replacement never erases them.
- Cross-peer attribution safety: inbound session records are attributed through the per-peer session-index table. A record is accepted on a learned endpoint only when its index belongs to that peer's session *and* the receive route matches that same peer's effective chains, and it must still open under that session's AEAD keys. A malicious peer echoing another peer's endpoint in its own addr-exchange therefore cannot attract or re-attribute the victim's traffic — at worst its own punch pings go where nothing answers, which is ordinary UDP loss.
- Punching requires no extra wire: once the authenticated exchange yields the endpoint, the ordinary encrypted per-chain ping is the punch (CX-6), sent immediately and then on cadence. The first authenticated pong or other control traffic on the direct chain ups it; `PONG_TIMEOUT` without traffic downs the attempt. Where the peers share no relay signaling the same direct pings are sent and failure stays silent per UDP semantics (CX-22).
- Initiation failover: the half-open initiation carries a deterministic snapshot of the viable chains (external first, then learned). When one chain exhausts its bounded five-attempt/250 ms budget without completing the handshake, the next chain is tried with a fresh bounded budget; when the queue is exhausted the half-open state closes until the next redial or CX-57 trigger. One stint stays bounded at attempts × viable chains.
- Chain installation is a teardown trigger only when the deduplicated external set actually changed: a byte-identical `add_chains` reinstall keeps the live session, handshake, measurement and selection state untouched instead of re-bootstrapping a no-op. Security teardown clears the replay cache and hello freshness memory with the session: answering a replayed INIT with the dead session's cached RESP/CONFIRM would authenticate nothing, and a retransmitted INIT after teardown is a fresh bootstrap attempt rather than a replay.

## Current limitations

A node registers at one relay. Migration of an established session across changed direct endpoints preserves the session but not chain evidence: liveness is session-scoped and a rehandshake re-punches learned endpoints from scratch.

A worker that dials a peer which stopped registering at that relay keeps sending by tag, because the chain says so. An `INIT` replayed from an earlier boot of the peer is not recognised as old.

`UNKNOWN_INDEX` is echoed but deliberately never triggers state removal or rehandshake because it is unauthenticated. Inbound payload is attributed only on live routes; liveness evidence is session-scoped and resets when the session is replaced.
