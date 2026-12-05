# 01 — Connectivity contract

Status: draft
Owns: the normative connectivity contract between nodes. This covers layers, identity, trust, contacts, connect info, pairing, paths, recovery, security invariants, errors, and constants.
Mechanism lives in [architecture/](../../architecture/). See transport 01, link 15, handshake 16, path control 13, netcore 10, recovery 11, and decisions D54–D66.
User-facing behavior (link states, status text, notices) is owned by `docs/specs/ui`.

## Design

**Layers.** One UDP socket per node. One QUIC connection per peer pair, carried relay-first:

```
handlers (pairing, sync, apps)  →  lattice-conn  →  QUIC over link peers  →  lattice-link  →  relay protocol
```

1. Handlers name no relay, path or key. No caller picks a path.
2. The link authenticates both peers before any QUIC packet. TLS with ed25519 raw public keys sits on top.
3. Every connection starts on the relay, so it is usable at once. It upgrades to a direct path by hole punching in the background. The relay stays as fallback.

**Trust.** No server account. A node's ed25519 key is its identity (NodeId); the contact names it.

4. The relay forwards ciphertext only: it never decrypts and never decides who may connect. A wrong relay can only deny service and observe metadata.
5. A relay has no identity and no pin. Every link authenticates the peer's NodeId, never the relay.
6. `latticed` accepts connections only from allowlisted NodeIds. Unknown NodeIds are refused at once.

**Pairing.** `lattice pair` on a worker prints connect info: `{worker contact, pair-id, pair-key}`. The user pastes it into the deck.

7. The pair-key is random, single use, and `PAIR_TTL`-bounded. It never crosses the wire. The deck proves it with a MAC inside a session pinned to the worker key.
8. Later connects use the same `connect` call, authenticated by the deck key. No third form, no secret on the wire.
9. Worker saves before `PairOk`; deck saves on receipt. After pairing each side stores the other's NodeId.

**Recovery.** The QUIC connection survives what it can; the deck redials what it cannot.

10. A send error is packet loss. An outage up to `SURVIVE_OUTAGE` keeps the connection; a stalled link still delivers input, in order.
11. A link shows unhealthy 2–3 s after every path dies. A lost link redials with capped backoff and resumes every stream from its cursor.
12. An OS network change or wake restarts recovery at once: registrations, punching, redial.

**Security floor.** No reply larger than its request. No peer state before key confirmation. Replay protection without clocks. DoS costs asymmetric: hash before state, cookie before Diffie–Hellman, trusted peers always get through. No QUIC before a session.

**Errors.** Stable namespaced codes: `transport.*`, `pair.*`, `relay.*`. Refusal is an active close, never a silent timeout. `pair.denied` stays deliberately undifferentiated.

## Details

### Contact and connect info

- CX-1. The only contact form is `udp://<node id>@<host>:<port>`. `node` is always the NodeId of the node addressed, never of a relay.
- CX-2. `at` is where to send: the node's home relay, or the node itself under relay `none`. The address does not say which; the dial rule finds out.
- CX-3. `host` is canonical. A DNS name is LDH labels: lower case, no trailing dot, at most 253 bytes, last label not all digits. An IP literal is IPv4 dotted decimal without leading zeros, or IPv6 in RFC 5952 form. Port 0 is rejected. Equality is by canonical form.
- CX-4. The text form uses the node id as 64 lowercase hex digits; IPv6 literals are bracketed.
- CX-5. A relay URL is `udp://host:port`, the same shape without the id. An `<id>@` form is refused.
- CX-6. Connect info is RFC 4648 base32 of the postcard-encoded `ConnectInfo{contact, pair_id, pair_key}`: lower case, no padding. It has no prefix and no version.
- CX-7. Decoding ignores case and surrounding spaces. It accepts only canonical base32 (whole-byte length, zero spare bits). It rejects trailing bytes and input over 1024 bytes.
- CX-8. A node with a home relay hands out only its public (relay) address, and only while registered. With relay `none` it hands out its direct address.
- CX-9. A saved contact never updates in v1. A worker that changes its home relay must be re-paired. A deck needs no re-pairing for its own changes: workers keep only its NodeId.
- CX-10. Allowlist and worker-list files hold one entry per line as `<id-or-contact> <name>`. `#` and blank lines are ignored. Writers use atomic temp-file-rename and remove stale temporary files.

### Identity and trust

- CX-11. The NodeId is the ed25519 public key. The node key file holds exactly 32 secret bytes, mode 0600. Any other size is an error; the file is never overwritten.
- CX-12. A NodeId is valid only when canonical, not small-order and torsion-free. An all-zero Diffie–Hellman aborts the handshake. One static key yields at most one peer.
- CX-13. The link's X25519 static key is the image of the node key. The NodeId in a contact therefore names it; contacts and pairing material carry no extra key.
- CX-14. Each host pushes its full paired-node list into the link as the trusted set at start and on every change. The set is replaced atomically; an oversized set fails and keeps the previous one.
- CX-15. Trusted NodeIds keep a guaranteed share of the handshake budget under flood and a reserved share of peer addresses.
- CX-16. The allowlist file `worker/decks` is the source of truth; the daemon keeps only a cache. Writes reread, merge, compare, and rename. The file is watched so removals and additions apply without restart.
- CX-17. Removing a deck line revokes it within about 2 s: new connections refuse and open ones close.
- CX-18. Only the process that holds a node key registers or dials with it: `latticed` on a worker, the deck on a deck.

### Pairing

```
worker                          deck
  | lattice pair                  |
  |  -> latticed: Pair{name}      |
  |  <- Connect{info}             |
  |  (pairing open, PAIR_TTL)     |
  |            user copies connect info
  |                  |------------>|
  |                  |  connect(contact, Pair{pair_id, pair_key})
  | <--- link handshake + TLS ---->|
  | <--- PairRequest{pair_id, deck_id, name, mac}
  |    (constant-time check; first valid wins;
  |     save allowlist; drop pair-key)
  | --- PairOk{worker name} ------>|
  |                  |  save worker contact, name
```

- CX-19. Only the running `latticed` pairs. `lattice pair` is a control-socket client; it never pairs itself. The deck is GUI-only.
- CX-20. `latticed` holds exactly one open pairing, in memory. A new `lattice pair` replaces it at once. Closing the CLI does not cancel it.
- CX-21. `latticed` needs its own contact first: registered at its home relay, or relay `none`. Without one it fails and creates no pairing.
- CX-22. `pair_id` is 16 random bytes shown as a UUID. The pair-key is 32 random bytes. Both come from the OS RNG; the pair-key derives from nothing else.
- CX-23. The pair-key is single use and expires `PAIR_TTL` after creation. It is never stored after pairing and never crosses the wire — only a MAC of it does. It never enters logs or `argv`; `Debug` redacts it.
- CX-24. The deck connects with `connect(contact, Pair{pair_id, pair_key})`. Its first and only frame is `PairRequest{pair_id, deck_id, name, mac}`.
- CX-25. `deck_id` is the deck's NodeId, a function of its public key. `mac` is a keyed hash under the pair-key over a context string and the length-prefixed request fields.
- CX-26. The worker takes the peer NodeId from the handshake. A `deck_id` that differs from it is refused.
- CX-27. While a pairing is open, the worker serves a pairing connection from any NodeId. Outside that it refuses unknown NodeIds at once.
- CX-28. Each pairing connection must send `PairRequest` within `PAIR_TIMEOUT`. At most 8 pairing connections run at once. A pairing frame body is at most 4 KiB.
- CX-29. The check is atomic and constant-time. A valid `PairRequest` before the TTL: the worker saves `deck_id` and name, marks the pairing used, drops the pair-key, sends `PairOk{worker name}`.
- CX-30. The first valid request wins. Any other request is refused and writes nothing. A wrong `mac` leaves the open pairing unchanged.
- CX-31. Commit order: the worker saves before `PairOk`; the deck saves on receipt, replacing any line with the same worker NodeId.
- CX-32. A lost `PairOk` is availability-only damage. Repair is to run `lattice pair` again and add again.
- CX-33. Every later connect is `connect(contact, Deck{deck_id, deck_key})` with no pair-key. The deck key authenticates it in the link handshake, in TLS, and in any signed request.
- CX-34. An unknown `deck_id` is refused as `transport.refused` with nothing written. There are exactly two identity forms and no third.
- CX-35. The deck signs no worker reply. The worker's identity is pinned by the link and TLS to the NodeId in the contact.
- CX-36. The postcard enum tags of the removed `PairDenied` and `PairDone` messages stay reserved and are never reused.

### Paths

- CX-37. Each node may have a home relay, set as `udp://host:port`. The value `none` means no home relay and governs only the home relay.
- CX-38. The deck keeps no relay setting and registers at no relay of its own. It dials worker contacts only.
- CX-39. A node registers at its home relay on start and keeps the registration alive. Registration is signed by the node key over the relay nonce, timestamp and cookie.
- CX-40. After `REG_SILENCE` with no `REG_OK` or `PONG` the node re-registers at once, then retries with backoff `REGISTER_BACKOFF` until `REG_OK`. A network change, wake, local send failure, dead relay path or new observed address restarts the waits.
- CX-41. Return routability is proven by a cookie before the relay creates any state. A fresh registration replaces the node's previous token.
- CX-42. One registration per NodeId per relay. An extra registration lives while a dial or a peer path uses it, then expires.
- CX-43. To connect to node X, the dialer resolves X's contact once. The dialer's own home relay is used through the home registration with no probe.
- CX-44. Any other `host:port` gets one flight: an anonymous relay probe plus a link `INIT`. The probe carries no node identity.

```
dialer sends at once:    relay probe  ──►  host:port     (a relay answers COOKIE)
                         link INIT   ──►  host:port     (node X answers RESP)
COOKIE echoing probe nonce -> relay: register there, handshake through it
valid RESP from <node>            -> direct session; wins over any relay answer
no QUIC before a session exists   -> one NodeId never has two QUIC legs
```

- CX-45. A `COOKIE` echoing the probe's nonce means relay: the dialer registers there and handshakes through it.
- CX-46. A valid `RESP` from `<node>` wins over any relay answer: the session is direct.
- CX-47. `DIAL_BUDGET` covers the dial up to an established QUIC connection. Through a relay, punching starts once the peer is connected.
- CX-48. A wrong key at `host:port` fails the link handshake there and reports `transport.unreachable`, not `transport.identity_mismatch`.
- CX-49. Candidate lists travel end to end inside encrypted, authenticated session records. The relay only carries them. No relay message coordinates punching.
- CX-50. A punch round pings each candidate every `PUNCH_INTERVAL` for `PUNCH_BUDGET`. It starts only on an announce: registration up, network change, wake, new observed address, or a changed list. It never runs periodically.
- CX-51. No birthday probing. A symmetric NAT stays on the relay.
- CX-52. A path is alive from its first authenticated `PONG` and dead after 2 missed pings. Every path of every connected peer is pinged every second.
- CX-53. Traffic upgrades to a direct path after 2 better ping rounds. It falls back to the relay 2–3 s after the direct path dies. Each packet goes on exactly one path.
- CX-54. Punching runs only for connected peers, never for a grace or dial hold.
- CX-55. With the `direct` setting off there are no direct paths at all. Links stay on relay; a node with relay `none` is then unreachable.
- CX-56. Peers on different home relays connect. A reply to a peer on a relay path goes through the relay that delivered that peer's traffic.

### Recovery

- CX-57. A send error is packet loss. It never ends a connection.
- CX-58. When a link ends, the deck dials the worker again. Panes and their viewers stay.
- CX-59. Dial waits start at `RECONNECT_FIRST`, double after each failed dial, cap at `RECONNECT_MAX`. A dial open within `CONNECT_TIMEOUT` counts as reached; a budget miss is a failed dial.
- CX-60. An opened link, a network change or a wake resets the wait. A network change or wake while the link is lost dials at once.
- CX-61. On reconnect the deck resumes every stream from its cursor. The worker keeps all state.
- CX-62. The heartbeat is the peer ping: every second on every path, outside QUIC. It also keeps NAT UDP mappings alive. QUIC keep-alive stays `KEEP_ALIVE`, since peer pings never reach QUIC.
- CX-63. The link shows unhealthy when every path missed 2 peer pings in a row: 2–3 s after failure, whatever QUIC sends.
- CX-64. The connection ends only when QUIC ends it: a close, a stateless reset from a restarted peer, or the idle timeout `SURVIVE_OUTAGE`.
- CX-65. Input sent while the link is stalled stays on the same connection and arrives in order on recovery. Input while the link is down is dropped, shown to the user, and never replayed late.
- CX-66. An outage up to `SURVIVE_OUTAGE` keeps the connection. Recovery after the network returns is at most 2 s with an OS event.
- CX-67. A network change or wake starts recovery within 100 ms. With an OS event, a wifi or cellular switch keeps the same connection: TTR p50 ≤ 1 s, p95 ≤ 2 s.
- CX-68. Without an OS event, a NAT rebinding is detected within 5 s while traffic flows, with TTR p95 ≤ 5 s.
- CX-69. On wake the node re-registers at once. A wake is seen by the OS event or by the wall clock jumping past the monotonic clock.
- CX-70. After a sleep longer than `SURVIVE_OUTAGE`, the old connection ends and the deck redials. TTR ≤ 2 s.
- CX-71. A restart of either side resets the old connection within one tick plus 3 RTTs after the restarted node's `REG_OK`. This also holds on a punched direct path; recovery there runs through the relay.
- CX-72. Session keys rekey at `REKEY_AFTER` and on each accepted `REG_OK` or `NetworkChanged`. An outage across the rekey moment recovers on the old keys.
- CX-73. No session sends past `REJECT_AFTER_MAX` from its handshake. A re-handshake continues until a session confirms or the connection idles out.
- CX-74. Path selection after a failure or a better path appears completes within 1–3 s, without flapping.
- CX-75. RTT shown to the user is the minimum of the current path's last 3 ping samples. A stalled link has no alive path and shows no RTT.

### Security invariants

- CX-76. The relay sees only ciphertext plus metadata: who talks to whom, when, how much.
- CX-77. Candidate lists are encrypted, so the relay does not see LAN addresses.
- CX-78. The relay probe carries no node identity. The `INIT` identity is encrypted to the responder only; a signed `REGISTER` goes only to an address that answered as a relay.
- CX-79. No reply is bigger than the request that caused it, on the relay path and on the link path.
- CX-80. A message without a valid handshake tag costs one keyed hash and no state. Under load, a handshake without a return-routability proof costs no Diffie–Hellman.
- CX-81. A trusted pair handshakes during a flood of untrusted handshakes. A first contact through a flooded relay still gets its fair share within the dial budget.
- CX-82. Replay protection uses no clock: handshake boot id plus per-boot counter, sliding window on session records. A backward clock step blocks no handshake.
- CX-83. `UNKNOWN_INDEX` is unauthenticated. It may only trigger a re-handshake; it never removes a session, peer or path.
- CX-84. Only authenticated evidence moves a pair off a direct path: missed sealed pongs, or a re-handshake that failed there.
- CX-85. A peer address exists only after key confirmation and is never reused while anything names it.
- CX-86. `accept` yields exactly the NodeId whose key ran the handshake.
- CX-87. Unknown `pair_id` or `deck_id` is refused with nothing written.
- CX-88. The pair-key is single use, TTL-bounded, redacted, and only ever a MAC on the wire.
- CX-89. Whoever holds a node's static secret can pass the link handshake as any initiator. But TLS still requires that initiator's own ed25519 key, so no QUIC connection opens.
- CX-90. The pairing secret is a pairing secret only; the link layer never sees it.

### Error semantics

- CX-91. Error codes are stable, namespaced strings: `<area>.<name>`. They are the contract between worker, deck and user surfaces.
- CX-92. Connectivity codes: `transport.unreachable`, `transport.refused`, `transport.identity_mismatch`, `transport.closed`, `transport.unresolved`.
- CX-93. Pairing codes: `pair.invalid_code`, `pair.denied`, `pair.timeout`, `worker.not_running`, `worker.busy`.
- CX-94. Relay codes: `relay.timeout`, `relay.unresolved`.
- CX-95. `pair.denied` is deliberately undifferentiated: wrong mac, used, expired, replaced, or no open pairing. The fix is always to run `lattice pair` again.
- CX-96. Refusal is active, never a silent timeout. A refused connection closes at once; the peer fails fast.
- CX-97. A close with reason refused makes every stream on the connection fail with `transport.refused`. A generic close yields `transport.closed`.
- CX-98. Once a connection has ended, every later status call returns the ending error at once. Callers stop polling it.
- CX-99. A dial that reaches nothing within `DIAL_BUDGET` fails `transport.unreachable`. A host that does not resolve fails `transport.unresolved` or `relay.unresolved`.
- CX-100. Malformed connect info fails `pair.invalid_code` before anything is dialed. No `PairOk` within `PAIR_TIMEOUT` fails `pair.timeout`.
- CX-101. `shutdown()` closes every connection with the generic close code and waits at most `SHUTDOWN_WAIT` for each peer to be told. Exiting without it loses queued packets.

### Constants and limits

All values are normative; proposed ones may still move with owner sign-off.

| Constant | Value | Rule |
|---|---|---|
| `PAIR_TTL` | 300 s | CX-23 |
| `PAIR_TIMEOUT` | 15 s | CX-28 |
| Pairing connections at once | 8 | CX-28 |
| Pairing frame body | ≤ 4 KiB | CX-28 |
| Connect-info input | ≤ 1024 bytes | CX-7 |
| `DIAL_BUDGET` | 5 s | CX-47 |
| `CONNECT_TIMEOUT` | 5 s | CX-59 |
| `RECONNECT_FIRST` / `RECONNECT_MAX` | 500 ms / 8 s | CX-59 |
| Peer ping cadence | 1 s, dead after 2 missed | CX-52 |
| `KEEP_ALIVE` (QUIC) | 5 s | CX-62 |
| `SURVIVE_OUTAGE` | 120 s | CX-64, CX-66 |
| Registration keepalive | 25 s | CX-39 |
| Registration `ttl` | 90 s | CX-39 |
| `REG_SILENCE` | 60 s | CX-40 |
| `REGISTER_BACKOFF` | 1, 2, 4 s, then every 5 s | CX-40 |
| `REGISTER` freshness | ±30 s | CX-39 |
| `PUNCH_INTERVAL` / `PUNCH_BUDGET` | 100 ms / 5 s | CX-50 |
| Direct upgrade | 2 better ping rounds | CX-53 |
| Relay failover | 2–3 s after failure | CX-53 |
| `REKEY_AFTER` / `REKEY_TIMEOUT` | 120 s / 5 s | CX-72 |
| `REJECT_AFTER` / `REJECT_AFTER_MAX` | 180 s / 360 s | CX-72–73 |
| `HANDSHAKES` | 128/s: 32 trusted, 64 proven, 32 open | CX-15, CX-80–81 |
| Per-source `INIT` rate | 8/s under load | CX-80 |
| `MAX_TRUSTED` | 256 NodeIds | CX-14 |
| Peer addresses | 4,096 pool, 256 reserved for trusted | CX-85, CX-15 |
| `SHUTDOWN_WAIT` | 1 s | CX-101 |
| Worker default listen | `0.0.0.0:7441` | — |
| Node key file | 32 bytes, mode 0600 | CX-11 |
| Relay node cap | 131,072 | — |
| Relay `REGISTER` rate | 10/s, burst 20, per IPv4 or IPv6 /48 | — |
| Relay tracked sources | 65,536 | — |

### Open questions

- TBD: should `latticed` refuse to start while another process holds `worker/node.key`? Two processes with one key replace each other's relay binding.
- TBD: does the worker side need relay hints to detect a silent rebinding within 5 s (CX-68)? The deck side is specified.
- TBD: a busy sender after an outage over ~60 s loses the connection at the QUIC idle timeout before `SURVIVE_OUTAGE` recovery (D61). Accept, or keep it?
- TBD: per-message signing of post-pairing traffic is undecided (15-link rule 8). It bounds what CX-33 can promise.
- TBD: public relay host, and does the `none` default change when one exists?
- TBD: ping cadence on cellular and in the background? The deck keeps 1 s everywhere until then.
