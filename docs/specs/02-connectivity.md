# 02 — Connectivity and sync

Status: draft
Owns: user-visible link behavior, worker states, device sync states.
Mechanism: [architecture/01-transport.md](../architecture/01-transport.md), [02-sync.md](../architecture/02-sync.md).

## Summary

Every connection starts on a relay, so it is usable at once. It upgrades to a direct path by hole punching in the background.
All traffic is QUIC, end-to-end encrypted between nodes. Relays see only ciphertext.
The user's devices sync settings and layouts with each other directly. No server holds the plaintext.

## Link

1. Connect = dial the worker's NodeId. Traffic flows over the relay immediately.
2. In parallel, both sides probe for a direct path: they swap candidate lists signed by their node keys through the relay, and ping them for 5 s (architecture/13-path-control.md, rules 26–34; D63). An unsigned or wrongly signed list is dropped. Once a direct path answers, traffic moves to it after 2 better ping rounds, without interruption.
3. Symmetric NAT or failed punch → stay on relay (`staying on relay (rtt 64ms)`). A node punches again after a network change, a wake or a new observed address, never periodically. Losing the direct path falls back to the relay 2–3 s after the failure, on the same connection (FR9).
4. Path changes (NAT rebinding, wifi → cellular) migrate inside the same QUIC connection. Sessions do not restart. Timing: Fast recovery below.
5. Lost connection (e.g. mobile app backgrounded) → reconnect and resume every stream from its cursor. Workers keep all state.
6. Link type and RTT are always visible: worker card, pane header, status bar (`direct · 18ms`, `relay · 64ms`). The RTT comes from the peer ping: the minimum of the current path's last 3 samples (D58). A `stalled` link shows no RTT (Link states).
6a. The link glyph follows the path: the ring with `via <relay host>` on a relay, the dot on a direct path. A path change (relay → direct after a punch, direct → relay when the direct path dies) keeps the session and its panes (rule 4; FR9). Simulator: Machines › `Punch direct` and `Kill direct path` (proposed).

### Reconnect (M1, direct only)

7. When a link ends, the deck dials the worker again. Panes and their viewers stay.
8. Waits between dials: `RECONNECT_FIRST` = 500 ms, doubled after each failed dial, capped at `RECONNECT_MAX` = 8 s (proposed).
9. A dial that does not open a link within `CONNECT_TIMEOUT` = 5 s (proposed) counts as failed. So does a dial that reaches no session within its budget (rule 19b): the next dial waits, then tries again.
10. A link that opens resets the wait to `RECONNECT_FIRST`.
10a. A network change or a wake also resets the wait. While the link is lost, the deck then dials at once (FR5; D55).
11. After a link opens, the deck subscribes to `worker/apps` and to each viewer's stream at the version it holds. The worker sends only what is missing (architecture/06-apps.md, Sync to viewers). The first `worker/apps` state reattaches the instances no pane shows (03-sessions.md › Reattach).
12. A pane action sent while the link is down (connecting or lost) fails: `create` with `deck.offline`; input is dropped. A `stalled` link is not down: actions and input go on the connection (FR8).
12a. Views reach the link task through one bounded command queue of `CMD_QUEUE` = 256 commands (proposed). A view never blocks on it: every send is a `try_send`. Queued commands keep their order. On a full queue:
   - `create`, `close` and a worker switch (01-pairing.md, rule 9) wait for room in a task. None is ever lost. The pane shows `Starting <App>…` or `closing` meanwhile.
   - Input, a resize and `Dismiss` are dropped with a warning in the log. A dropped resize is fixed only by the next resize.
   - OS changes never enter the queue (Loss detection), so a full queue loses none.
   - TBD: confirm the bound. TBD: should input dropped on a full queue get a notice?
13. The rail and the status bar show the active worker's link state (Link states below).

Loss detection (D55, D58):

- The heartbeat is the peer ping: every 1 s (proposed) on every path, outside QUIC (architecture/13-path-control.md). It also keeps NAT UDP mappings alive, well below the ~30 s seen behind a VPN NAT.
- QUIC keep-alive stays `KEEP_ALIVE` = 5 s (proposed). Peer pings never reach QUIC, so it alone keeps QUIC from its idle timeout.
- TBD: ping cadence on cellular and in the background? The deck keeps 1 s everywhere until then (architecture/13-path-control.md › Open questions).
- OS events (macOS): the deck reads NSH's `network()` (Network.framework's path monitor) and `wake_count()` (`NSWorkspaceDidWakeNotification`). The OS effect writes each value into a latch (a `watch`), never into the command queue (rule 12a). The latch keeps the last value and counts each change after the first. The link task turns each new count into one `NetworkChanged`, which calls `Transport::network_changed` and feeds `Link` (rule 10a; FR2). Changes it has not read yet coalesce into one: one `network_changed` covers them. The OS effect keeps nothing. TBD: `network()` changes only when the link kind, `expensive` or `constrained` changes, so a Wi-Fi → Wi-Fi switch with no offline gap is not seen. Ask NSH for a path-update counter like `wake_count()`? Until then FR3 falls back to ping detection: the relay path dies 2–3 s after the switch and re-registers at once (architecture/13-path-control.md, rules 11 and 17), as S3 does without an OS event (2.2–3.2 s, within FR4's 5 s). iOS: M2.7.
- A silent link shows `stalled` 2–3 s after it fails (FR7). A send error is a lost packet (FR1): its ping counts as missed, so a storm shorter than 2 ticks never stalls. It ends (`lost`) only when QUIC ends it: a close, a stateless reset from a restarted peer, or the idle timeout `SURVIVE_OUTAGE` = 120 s (proposed).

### Link states (deck)

| State | Glyph | Status bar text |
|---|---|---|
| connecting | ring (idle) | `build-01 · connecting` |
| up | dot (direct) or ring (relay) | `build-01 · direct · 3ms` |
| stalled | bar (waiting) | `build-01 · stalled · relay` |
| lost | square (error) | `build-01 · reconnecting · <error code>` |
| no worker | dim ring (offline) | `no worker` |

The deck links to every paired worker when it starts, not only the active one (proposed, owner). Each has its own link and state.
Canvas: "Desktop — Add worker · invite flow · no worker · link states" (frames 7–8) and "Mobile — Terminal · link stalled → lost".

`stalled` text: `<worker> · stalled · <path>`, where `<path>` is `direct` or `relay`. It drops the RTT: a stalled link has no alive path, so no sample (D58). It reuses the `waiting` bar. The bar differs in shape from the dot, ring and square, so hue never carries the state alone.

Retry display: each dial after a loss shows `connecting` (ring) until it opens or fails. During the wait before it, the link shows `lost` with the last code. So a failing worker alternates `reconnecting · <code>` and `connecting`. Simulator: `Drop link` shows `reconnecting · transport.closed` for 2 s, then `connecting`, then up.

Transitions: connecting → up when the link opens. up → stalled when the transport reports the peer not healthy; stalled → up when it reports it healthy again. up or stalled → lost when the connection ends. lost → connecting after the wait (rules 8–10a). FSM: [architecture/10-netcore.md](../architecture/10-netcore.md) › Link.

### Worker status (proposed)

Each paired worker shows a status indicator on its rail entry (design-system components.md › Worker rail). It has three states.

| Status | Link states | Hue | Glyph | Label |
|---|---|---|---|---|
| connected | up | green (`status/live`), `online` | dot (direct) or ring (relay), both green | `connected` |
| connecting | connecting, stalled | yellow (`status/wait`), `waiting` | bar | `connecting` or `stalled` |
| offline | lost, refused (`transport.refused`) | red (`status/alert`), `error` | square | `offline` or `refused` |

1. Every status has a distinct shape and a text label, never hue alone (design-change.md, Design invariants: "State = shape + hue. Never hue alone").
2. The selected worker's status line shows its state in text, for example `gpu-02 · stalled · last seen 12 s ago`. TBD: exact label wording?
3. A stalled or offline worker keeps its last tree on screen, with the stalled marker (03-sessions.md, rule 35). Its tree actions are refused with `deck.offline` (rule 12; architecture/02-sync.md › Shared UI state, rule 5).
4. `stalled` stays a status of its own: it shows yellow (`status/wait`), not red (`status/alert`). TBD: rule 12 and FR8 send actions and input on a stalled link; are tree actions on a stalled worker refused (rule 3), or sent?

This changes the `connecting` glyph from the idle ring to the `waiting` bar, and an unreachable worker from the dim ring to the `error` square. TBD: update the canvas and simulator to match (design-change.md)?

### Fast recovery (D55)

Mechanism: [architecture/10-netcore.md](../architecture/10-netcore.md). Scenarios and their TTR: [architecture/11-recovery-scenarios.md](../architecture/11-recovery-scenarios.md). All numbers are proposed.

- **TTR** (time to recover): from the deck having a working network (an OS path event, or the first packet that gets through) until input reaches the worker and a screen update reaches the deck.
- **No interruption**: no instance restart, no pane reload, no full resync while the QUIC connection survives. Input inside one connection is never lost or duplicated. The UI shows `stalled`, not an error.

| Code | Requirement |
|---|---|
| FR1 | A send error is packet loss. It never ends a connection |
| FR2 | An OS network-change or wake event starts recovery within 100 ms |
| FR3 | Wi-Fi switch, or Wi-Fi ↔ cellular, with an OS event: the same QUIC connection survives on the relay path, with no interruption. TTR p50 ≤ 1 s, p95 ≤ 2 s |
| FR4 | No OS event (NAT rebinding): detected within 5 s while traffic flows. TTR p95 ≤ 5 s. Deck side: NetCore. TBD: worker side may need relay hints (architecture/10-netcore.md › Later options)? |
| FR5 | An outage up to `SURVIVE_OUTAGE` = 120 s keeps the connection. TTR after the network returns: ≤ 2 s with an OS event; without one, ≤ `REGISTER_RETRY` (5 s) + 0.2 s, the next suspect retry. While the relay registration lives, the next peer ping recovers it sooner: ≤ 1.2 s (architecture/11-recovery-scenarios.md, S10). A longer outage gets a new connection with cursor resume (architecture/02-sync.md, rule 1). With an OS event its TTR is ≤ 2 s: the event resets the backoff (rule 10a). Without one, the next dial waits at most `RECONNECT_MAX` TBD: a busy sender after an outage of over 60 s loses the connection at the QUIC idle timeout and the link redials (architecture/decisions.md › D61). Accept, or keep it? |
| FR6 | Sleep and wake: on wake the node re-registers at once. A wake is seen by the OS event, or by the wall clock jumping past the monotonic clock. A suspended process is not a wake: its peer ping finds a dead path 2–3 s after it resumes. After a sleep longer than `SURVIVE_OUTAGE` the worker's stateless reset ends the old connection, and the deck redials. TTR ≤ 2 s |
| FR7 | The link shows `stalled` when every path missed 2 peer pings in a row: 2–3 s after it fails, whatever QUIC sends (D58). Path and RTT update live |
| FR8 | Input while `stalled` stays on the same connection and arrives in order on recovery. Input while `lost` is dropped and shown (rule 12), never replayed late |
| FR9 | A node selects a good path within 1–3 s of a path failure or of a better path appearing, without flapping. Latency is known while some path is alive; a `stalled` link has no alive path, so it shows no RTT (owner; D58). Failover: the switch comes 2–3 s after the failure. Its TTR adds 2 RTTs of the new path for QUIC, so it may reach 3 s + 2 RTTs (3.12 s at a 60 ms RTT); the 1–3 s bound is on path selection. Upgrade: after 2 better ping rounds, 2–3 s after the path appears (architecture/13-path-control.md) |

Scope: relay mode. Direct-only (`none`) pings its direct path like any other (D58). Hole punching and the selector landed with M2.5 (D63). Out of scope: multipath, a TCP fallback, iOS background sockets, failover between relays, updating saved contacts (rule 31; follow-up), DNS re-resolve and dual stack, port mapping, birthday probing, 0-RTT.

Input notice. One line in the pane, above its input, never in the terminal output. A viewer draws its own prompt or input inside its view tree, so the deck draws the notice under the viewer, at the bottom of the pane. A deck-drawn input (mobile extra keys and input bar) goes under the notice, as on the canvas:

| When | Glyph | Text | Action |
|---|---|---|---|
| Input sent while `stalled` | bar (waiting) | `stalled · <n> inputs in flight · arrives in order when the link recovers` | None. It clears on `stalled → up` |
| `stalled → lost` with input in flight | square (error) | `link lost · <n> inputs not delivered · not resent` | `Dismiss` |
| Input while `connecting` or `lost` (rule 12) | square (error) | `deck.offline · <n> inputs not delivered · not resent` | `Dismiss` |

- "In flight" means input sent since the stall began (owner). Input sent while `up` never counts, acknowledged or not.
- An input is one key, submit or press event of a pane's viewer. A resize is not input. TBD: should a terminal's keystrokes group into one input per line, as the canvas shows (`git status · cargo build`)?
- `<n> inputs` reads `1 input` for one.
- Under the text, the notice lists the last 3 inputs in mono, joined by ` · `, so the user can type them again. More than 3 adds ` · …`. An empty submit shows `(empty line)`. A key shows its chord (`ctrl+c`, `enter`). TBD: key and press labels in the canvas?
- The in-flight list and the not-delivered list are kept per pane. The in-flight notice shows while it has inputs; otherwise the not-delivered notice shows.
- `stalled → lost` moves the in-flight inputs to the end of the not-delivered list. The text reads `deck.offline` when every listed input was refused offline (rule 12), else `link lost`.
- `Dismiss` empties the not-delivered list. A pane whose instance closed loses both lists.
- The deck never resends them (FR8). A new connection starts with no inputs in flight. The not-delivered list stays across a reconnect until `Dismiss`, so the user sees what was lost.
- Simulator: Machines › `Stall link`, then `Recover` (stalled → up) or `Drop link` (stalled → lost).

## Relay (M2)

Implemented (M2.8) in `lattice-relay-proto`, `lattice-quic` and `latticed`: rules 16–17 and 19–24. Rule 26 is measured in `lattice-link` (`RelayStatus::rtt`, `last_ack`; proposed), and rule 28's test runs there (`LinkHandle::test_home`). The worker pins in `config.toml`. Implemented (M2.13, D54): the address form, the dial rule 19a and rule 21a, the deck's relay setting and pin in `lattice-deck`. Implemented (D64 step 6): rule 19b steps 1–3 and 5 in `lattice-link` (`LinkHandle::reach`); hosts then `connect`. Implemented (D64 step 7): rule 19b step 4. Implemented (M2.5, D63): the direct upgrade of rule 19. Planned: the status display (M2.10).

Mechanism: [architecture/01-transport.md](../architecture/01-transport.md) › Connect sequence, and Relay wire format rules 24–28 (relay id pin). Settings: [10-settings.md](10-settings.md).

14. Each node (deck and worker) has a **home relay**, set as a URL `udp://host:port`. The scheme selects the relay protocol. Only `udp` exists. TBD: which later schemes (`wss://`, `quic://`)?
15. The value `none` means no home relay: peers reach the node directly, as in M1 (rules 7–10; 01-pairing.md › Addresses). `none` governs only the home relay: the node may still dial a peer through that peer's relay (rule 19). `none` is the default until a public relay exists. TBD: public relay host?
16. A node registers at its home relay on start and keeps the registration alive. Keepalive every 25 s (01-transport.md, Relay rule 3).
17. Once registered (`REG_OK`), the node has a **public address**: `udp://<its node id>@<relay host>:<relay port>` (01-pairing.md › Contact; D54). It is the node's only published contact point. A node with relay `none` is reached at `udp://<its node id>@<ip>:<port>` instead. Either one is the node's **contact** (glossary).
18. Relay first: a node with a home relay hands out its public address (invite, `PairRequest`, user Doc), and only while registered. It never hands out its direct address. With relay `none` it hands out its direct address.
19. To connect to node X, the dialer uses X's contact `udp://X@host:port`. When `host:port` is a relay (rule 19a), it registers there unless it is registered there already. It sends QUIC through `SEND` at once (relay first), then upgrades to direct by hole punching when possible (rule 2; M2.5). The relay stays as backup. When `host:port` is X itself, the dialer sends QUIC to it directly.
19a. Dial rule (D54; superseded by rule 19b with D64). The contact does not say whether `host:port` is a relay. The dialer finds out by a race:
   1. Resolve. The dialer resolves `host` once per dial. It takes the first address, in resolver order, of its socket's family (deck: IPv4; worker: the family of `listen.addr`). No such address fails the dial with `transport.unresolved` (proposed).
   2. Home relay. When that address is the dialer's own home relay, it dials through its home registration. No race runs.
   3. Race. Otherwise the dialer starts two legs toward that address at the same moment, t0:
      - Relay leg: the relay probe, a `REGISTER` with all-zero `node_id`, signature and cookie (01-transport.md, Relay rule 29). It goes out at t0, then 300 ms, 900 ms, 2.1 s and 4.5 s after t0 (gap 300 ms, doubled each time; proposed).
      - Direct leg: a QUIC Initial to the address, with TLS pinned to `<node>`.
   4. The relay leg wins on a `COOKIE` from the probed `ip:port` that echoes the nonce of one of its probes. The probe runs on the node's one UDP socket; a `COOKIE` is admitted only from the probed `ip:port` with one of its nonces (01-transport.md, Paths rule 10; D56). The direct leg wins when the QUIC handshake completes and TLS verified `<node>`. The first win cancels the other leg.
   5. Each endpoint drops the losing leg's datagrams by their first byte: a relay drops QUIC, and a QUIC endpoint drops `0x01` (01-transport.md, Relay wire format).
   6. Relay won: the dialer registers there with its pin for that `host:port`, else with the id from the `COOKIE` (rules 21 and 23). It then sends QUIC through `SEND`. A `COOKIE` without an id, with no pin, gives `relay.no_id` (rule 24).
   7. Direct won: the dialer keeps the direct connection. A relay id pin for that `host:port` is wrong, and the dialer removes it (rule 21a).
   8. Budget. The race and the winning leg share one budget, `DIAL_BUDGET` = 5 s (proposed), counted from t0. It is the connect budget of 01-transport.md, Connect sequence step 3. A dial still open at its end fails. A host may bound the whole dial, resolving included, by its own timer, and the first timer to end decides. The deck uses `CONNECT_TIMEOUT` (rule 9), which reports `deck.connect_timeout`. Pairing uses `PAIR_TIMEOUT` (01-pairing.md, rule 5), which reports `pair.timeout`.
   9. Failure. With no win within the budget, the dial fails with `transport.identity_mismatch` when the direct leg met another key, else `transport.unreachable`. A relay that answers only a later probe still wins. A relay down for the whole race costs one failed dial, never a wrong path: the dialer remembers no answer, and the next dial races again after the reconnect wait (rules 7–10).
   - The node id in the contact is checked by TLS on either path.
   - The probe carries no node identity. The dialer's NodeId and signature go only to an address that answered as a relay, in the registration of step 6.
19b. Dial rule from D64 (replaces rule 19a and the QUIC of rule 19 at D64 step 6; [architecture/16-link-handshake.md](../architecture/16-link-handshake.md) › Dial flow):
   1. Resolve `host` as in rule 19a step 1. The own home relay is dialed through the home registration, once it holds a token.
   2. Otherwise the dialer sends, at once, an anonymous relay probe and a link `INIT` for `<node>`, pinned or not. A relay answers only the probe, the node only the `INIT`. On the relay's `COOKIE`, the dialer registers there only when the `COOKIE`'s id equals its pin, or with that id when it holds none; another id fails with `relay.id_mismatch`. The `INIT` shows the dialer's identity only to `<node>`, encrypted; a signed `REGISTER` shows it only to an address that answered as the relay.
   2a. A valid `RESP` from `<node>` wins over any relay answer: the dial goes direct, and a pin for that `host:port` is dropped (rule 21a). `<node>` answers at that address, directly or through something that forwards for it.
   3. The link handshake runs through the relay, or directly to the node. It proves both NodeIds. No QUIC packet goes out before it, so one NodeId never has two QUIC legs.
   4. Through a relay, the link punches to a direct path once the QUIC connection is up, and falls back to the relay (D63).
   5. `DIAL_BUDGET` = 5 s covers the dial up to an established QUIC connection. A relay id mismatch fails with `relay.id_mismatch`, anything else with `transport.unreachable`; TLS still reports `transport.identity_mismatch` for a key the link did not see.
   Check: architecture/16-link-handshake.md, invariants 14–15.
19c. The path of a deck→worker link comes from the worker's contact (rule 19): its relay, then direct after a punch. The deck's home relay is only the deck's own contact, for invites and pairing (rule 18). It carries a link only when the worker's relay is the same `host:port` (rule 19a, step 2). (Proposed: a restatement for the settings UI.)
20. Peers on different home relays connect. A node may hold registrations at several relays: its home relay always, plus the relay of each peer it dials. An extra registration lives while a dial or a peer path uses it (proposed).
20a. A change of the deck's home relay applies live (10-settings.md, rule 29a; owner, proposed). The deck registers at the new relay at once. A link through the old home registration stalls (`stalled · relay`), then redials: `connecting`, then up on the worker's path. Input sent in the stall is not delivered (FR8). Direct links and links through other relays do not change. A change between `none` and a relay applies live too (proposed): to a relay, the deck registers there at once; to `none`, the home registration ends. While a dial or a peer path still uses it, it stays as an extra registration (rule 20), so a link on it does not stall. A new value at the same `host:port` with the same id is no change (proposed): `udp://<host:port>` pinned to an id and `udp://<id>@<host:port>` are one registration, which keeps its state.

### Relay id pin

21. A relay URL may carry the relay id: `udp://<relay id>@host:port` (64 hex digits) pins it explicitly and always wins. Without one, the node trusts the id the relay sends on first contact and pins it, keyed by the relay `host:port` (10-settings.md, rules 29 and 37). This holds for the home relay and for each peer's relay a node dials through (D54). Worker: `relay.id` + `relay.pinned_for` in `config.toml` for its home relay; a peer's relay is pinned in memory for the life of `latticed` (it dials a peer only to pair). Deck: `lattice.connectivity.relay_id` (device scope), one entry per relay `host:port`.
21a. A relay id learned through a peer's relay (rule 19a) is kept only once the dial through it opened. Then a `REG_OK` answered a `REGISTER` signed over that id, and TLS verified the target node through that relay (from D64: the link handshake through that relay completed). A dial that fails keeps nothing, so a forged `COOKIE` costs that one dial, never a lasting pin. A direct win at a `host:port` removes any pin for it (rule 19a, step 7; from D64 rule 19b, step 2a).
22. A `COOKIE` that shows another id is treated as spoofed and ignored; the node keeps retrying. After 3 (proposed) consecutive attempts that bring only mismatched ids and no `REG_OK`, the node stops registering there and reports `relay.id_changed` (01-transport.md, Relay rule 28). The user re-pins (10-settings.md, rules 31 and 44). `latticed` logs `relay.id_changed` with how to re-pin (10-settings.md, rule 40). A re-pin changes no contact, so paired decks keep working (rule 31).
23. A dial through a peer's relay uses the dialer's pin for that relay `host:port`, else pins on first contact (rules 21 and 21a; D54). A `COOKIE` that disagrees with the pin is a mismatch. Mismatched ids count as in rule 22, and each one triggers the next `REGISTER` at once. A dial that fails after any id mismatch reports `relay.id_mismatch`; otherwise `transport.unreachable` (01-transport.md, Connect sequence step 3). On a deck link, `relay.id_mismatch` offers `Re-pin` for that relay (10-settings.md, rule 31a).
24. A relay that sends no id, to a node with no pin: the node cannot register and reports `relay.no_id`. The user pins with `udp://<id>@host:port`.

Security trade-off: [architecture/03-identity-security.md](../architecture/03-identity-security.md) › Threat notes.

### Relay status

25. The deck shows the status of its own relay link (Settings › Connectivity › Status, 10-settings.md rule 30):

| Field | Example |
|---|---|
| Home relay | `udp://relay.example.com:7400` or `none` |
| Registration | `registering`, `registered`, `failed · relay.timeout`. After a live change (rule 20a): `registering · from <old host:port>` (proposed) |
| Public address | `relay.example.com:7400 · 7f3a…c91e` (relay `host:port` · first and last 4 hex digits of this node's id). `— (not registered)` while unregistered (rule 18) |
| Relay RTT | `relay rtt · 23ms` with its level glyph (table below) |
| Last keepalive | `4s ago`: age of the last `PONG` or `REG_OK` |
| Per peer | `build-01 · direct · 18ms` (dot), `gpu-02 · relay · 64ms · via relay-eu.example.com` (ring) |

25a. With relay `none` the block shows (rule 17; proposed): Home relay `none`; Registration `relay none · direct only` with the offline ring; a `Contact` row in place of Public address, `<ip>:<port> · <first and last 4 hex digits>` and `direct`; Relay RTT and Last keepalive `—`; the peers. `Test relay` is disabled. With `direct` off the deck has no path: Registration shows `no connection` in `error` with the error square, and Contact reads `— none` (10-settings.md, rule 30a).
25b. A notice line under the peers explains a state that needs one (proposed). It shows the state glyph, then the text. After a live change (waiting bar): `Relay changed, applied live. Links through <old host:port> stall briefly, then redial.` After `relay.id_changed` (error square): the relay sent another id, registering stopped, and `Re-pin` fixes it. With relay `none` and `direct` off (error square): `No path to this deck.`, then the cause and the fix (10-settings.md, rule 30a). `failed · relay.timeout` adds `· retrying every 5 s` to its row instead.
26. Relay RTT is the time from a `KEEPALIVE` to the next `PONG` (01-transport.md, Relay rule 30). A `PONG` later than 5 s (proposed, `RTT_SAMPLE_MAX`) gives no sample. The status shows the latest sample. TBD: smooth samples?
27. Registration shows `failed` with a code in two cases. One: no `REG_OK` came within 15 s (proposed: 3 `REGISTER` tries). A try is one `REGISTER` sent, resends after a `COOKIE` included. Two: a relay id error (rules 22–24). The node keeps retrying (01-transport.md, Relay rule 13), except after `relay.id_changed`, `relay.id_mismatch`, or `relay.no_id`. A single mismatched `COOKIE` never shows `failed`. The deck counts the 15 s from its start, from a live change (rule 20a), and from a lapsed registration (proposed).
28. `Test relay` sends a `KEEPALIVE` at once, or a `REGISTER` when unregistered. It shows the new RTT: from the test's start to the `PONG`, or to the `REG_OK` (a `REGISTER` that needs a fresh `COOKIE` takes two round trips). It shows the failure code after 5 s (proposed, `RELAY_TEST_TIMEOUT`): `relay.timeout`. A stopped registration fails at once with its code (`relay.id_changed`, `relay.no_id`). With no home relay the link fails at once with `link.no_home` (TBD: is `link.no_home` the right name? The button is disabled then). A home change while a test pends ends it at once (proposed): relay `none` fails it with `link.no_home`, another relay with `relay.timeout`, since the tested relay can no longer answer; a new id at the same address keeps it. The result row stays until the next test. States (proposed):

| State | Button | Result row `Test relay` |
|---|---|---|
| idle | `Test relay ⌘⇧T`, enabled | the last result, or none |
| running | disabled, spinner + `Testing…` | none |
| ok | enabled | RTT level glyph + `relay ok · 38ms` + `at 10:14:02` |
| failed | enabled | error square + `failed · relay.timeout` + `at 10:15:40` |
| relay `none` | disabled, `title` `No home relay: nothing to test` | none |

29. A relay link to a peer shows `via <relay host>`: the relay that carries it.
30. Rule 6 holds for every setting: no setting hides the link type or the RTT.
31. A saved contact never updates in v1. When a worker's home relay changes, each of its decks must pair with it again (01-pairing.md, rule 22). A relay key change needs a re-pin, not a new pairing (D54).

Relay RTT uses a signal-bars glyph (3 bars), so it never looks like the link dot or ring. Thresholds 50 ms and 150 ms are proposed.

| Relay RTT | Glyph | Token |
|---|---|---|
| < 50 ms | 3 of 3 bars filled, green | `rtt/good` |
| 50–150 ms | 2 of 3 bars filled, yellow | `rtt/fair` |
| > 150 ms | 1 of 3 bars filled, red | `rtt/poor` |
| down or unregistered | empty bars with a cross, red | `rtt/down` |

Codes: `relay.id_changed`, `relay.id_mismatch`, `relay.no_id`, `relay.timeout`, `relay.unresolved` (the relay host does not resolve), `transport.unresolved` (a contact host does not resolve, rule 19a). Proposed.
Canvas: "Settings · Connectivity", "Settings · Connectivity · states", "Mobile — Settings · Connectivity", "Mobile — Settings › Connectivity · states".

## Worker states

| State | Glyph | Meaning |
|---|---|---|
| online | dot | Direct path up |
| relay | ring | Reachable via relay only |
| offline | dim ring | Asleep or unreachable. Shows `asleep · 3h` |
| error | square | Link lost |

- Offline worker: panel shows "Asleep. Sessions restore when it wakes." and `Wake`. TBD: wake mechanism (Wake-on-LAN via another worker on the LAN?).

## Device sync

Synced between the user's decks (user `Doc`, E2E): device list, worker list, session list and layouts, port-forward config, app and extension settings, app/layout definitions.
Read live from workers, not copied between decks: terminal content, file content, agent events.

| Sync state | Text |
|---|---|
| synced | `sync · up to date` + `3 workers · 7 sessions · 2 agents` |
| syncing | `sync · syncing` + what (`pushing session layout`) |
| offline | `sync · offline` — workers still reachable, other devices may be stale |

## Open questions

- TBD: what does the Relay RTT row show while registered with no sample yet (rules 25, 26)? The deck shows `—` until the owner decides.
- TBD: relay regions and selection.
- TBD: is the optional ciphertext store on by default?
