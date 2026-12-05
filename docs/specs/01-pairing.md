# 01 — Pairing and identity

Status: draft
Owns: first-device setup, pairing workers and decks, removing nodes (user-facing flow), the connect info, `Contact`, the allowlist and worker list files, the `lattice pair` CLI.
Crypto and data model: [architecture/03-identity-security.md](../architecture/03-identity-security.md).

## Summary

There is no server account. The user's identity is a signed device list held by every node (M2.6).
The user runs `lattice pair` on the worker. It prints **connect info**: the worker's contact (its NodeId and public address), a `pair-id` (UUID) and a **pair-key**: a random, one-time key that is also the secret (D66). The user pastes it into the deck. The deck connects through the connection library `lattice-conn` (15-link.md › Connection layer) and proves the pair-key with a MAC in its pair request.
Only the running `latticed` on a worker pairs (D53, kept by D66). The deck makes no invite, keeps no relay setting and needs no relay of its own to pair (D65).
After pairing, each side stores the other's public key: the worker adds the deck's NodeId to its allowlist, the deck saves the worker's contact (which holds the worker's NodeId). A NodeId is a public key, and the deck's `deck_id` is that NodeId. Later connects go through the same `connect` call, authenticated by the key pair, with no pair-key. The pair-key is not kept.

## Behavior

### Pairing flow (D66)

Supersedes the deck-issued invite flow (D47, D53). Status: proposed. The address form follows D54 (ROADMAP M2.13).

1. `lattice pair [--name <worker name>]` on a worker sends `Pair{name}` to `latticed` over the control socket (11-control-socket.md). `latticed` creates `pair-id` (16 random bytes, shown as a UUID) and the pair-key (32 random bytes), both from the OS RNG. The pair-key derives from nothing else. It holds one open pairing, in memory. A new `lattice pair` replaces it at once.
2. `latticed` needs its own contact first: registered at its home relay, or relay `none` (02-connectivity.md, rules 17–18). Without one, it fails with the registration's code and creates no pairing.
3. The pair-key is single use and expires `PAIR_TTL` = 300 s after creation (proposed; the value of the former `INVITE_TTL`). `latticed` enforces both. Only the TTL ends an unused pairing: closing the CLI does not cancel it. The deck holds no pair-key state.
4. `latticed` answers `Pair` with `Connect{info}`. The CLI prints the connect info on stdout and exits 0. `latticed` logs `worker paired` when a deck pairs.
5. On the deck, `+` on the worker rail opens a popup with a paste field and `Add`. `Add` parses the connect info. A malformed one fails with `pair.invalid_code`, and the deck connects to nothing.
6. The deck calls `lattice-conn` `connect(contact, Pair{pair_id, pair_key})`. The worker NodeId in the contact is pinned by the link and TLS (02-connectivity.md, rule 19b). The deck registers at no relay of its own. The reply returns over the connection the deck opened. A worker key other than the pinned one aborts the connect with `transport.identity_mismatch`.
7. The deck's first and only frame is `PairRequest{pair_id, deck_id, name, mac}`. `deck_id` is the deck's NodeId (its public key). `name` is the deck name. `mac` is a keyed hash under the pair-key over `pair_id`, `deck_id` and `name` (15-link.md › Connection layer, rule 3), so the pair-key itself never crosses the wire. The worker takes the peer NodeId from the TLS handshake and refuses a `deck_id` that differs from it. `deck_id` tells the worker where to save the record.
8. While a pairing is open, `latticed` serves a pairing connection from any NodeId. Outside that, it refuses unknown NodeIds at once. Each pairing connection must send `PairRequest` within `PAIR_TIMEOUT` = 15 s (proposed), else it is refused. At most 8 pairing connections run at once (proposed).
9. A `PairRequest` whose `pair_id` names the open pairing, whose `mac` verifies under its pair-key, and which comes before the TTL: the worker saves `deck_id` and the name to its allowlist (rule 13), marks the pairing used, and sends `PairOk{worker name}`. The check is atomic and compares in constant time: the first valid request wins. The worker drops the pair-key then.
10. Any other request: the worker refuses the connection and writes nothing. A wrong `mac` leaves the open pairing unchanged.
11. On `PairOk` the deck saves (worker contact, name) to `deck/workers`, replacing a line with the same worker NodeId. Then it shows `paired` and links to that worker (02-connectivity.md, rules 7–10).
11a. Commit order: the worker saves before `PairOk`, the deck saves on receipt. A lost `PairOk` leaves the worker allowlisting a deck that does not list the worker. That grants the deck nothing new and costs only availability. Fix: run `lattice pair` again and add again; the allowlist line is replaced by NodeId.

Why it is safe without a PAKE: the worker's contact, `pair-id` and pair-key reach the deck through the user's own copy and paste. The deck reaches the worker inside a session pinned to the worker key, and sends only a MAC. A network attacker sees neither the pair-key nor a key it can swap.

### Later connects (D66)

11b. A paired connect is `lattice-conn` `connect(contact, Deck{deck_id, deck_key})`, with no pair-key. The deck's private key authenticates it: in the link handshake, in TLS, and in any request signed by `lattice-conn` (15-link.md › Connection layer, rule 3). The worker checks that `deck_id` is in its allowlist. An unknown `deck_id` is refused as `transport.refused`.
11c. `deck_id` is a function of the deck's public key. For simplicity it is the NodeId itself, and every id of a deck or a worker derives from its public key the same way.
11d. The worker's contact can change only by a new pairing (rule 22).

### Connect info (D66)

Connect info is printed by `lattice pair` and pasted into the deck. It has no prefix and no version: it is a plain developer format.

RFC 4648 base32 of the postcard-encoded `ConnectInfo`, lower case, no padding. Decoding ignores case and surrounding spaces. It accepts only canonical base32: a length that ends on a whole byte and zero spare bits. It rejects trailing bytes after the `ConnectInfo`, and anything over 1024 bytes.

| # | Field | Type |
|---|---|---|
| 1 | contact | `Contact` of the worker (below); its NodeId is the worker to dial and pin |
| 2 | pair_id | UUID, 16 bytes. Names the open pairing |
| 3 | pair_key | 32 random bytes, one use. The one-time secret |

The pair-key is a secret: it never goes into logs, `argv`, or the control socket's logs (`.rules/engineering.md`, Security). `Debug` redacts it.
The postcard enum tags of the removed `PairDenied` and `PairDone` messages stay reserved and are never reused.

### Access

12. `latticed` accepts a connection only from a NodeId in its allowlist (03-identity-security.md, Access control rule 1). It closes any other connection at once as refused. The deck fails with `transport.refused` and does not wait for a timeout.
13. The file `worker/decks` is the source of truth; `latticed` keeps only a cache of it.
   - Before every allowlist write, `latticed` rereads the file, records its blake3 hash, and merges its change into it. It never writes from its cached copy, so a line deleted by hand is never written back.
   - Before it renames the merged file over `worker/decks`, it compares the file's hash with the recorded one. On a change it rereads and merges again, so a concurrent hand edit is not lost.
   - `latticed` watches `worker/decks` for changes, so editors that save by rename are seen. It polls the file every 1 s (proposed), as it does `config.toml`. As with `config.toml` (10-settings.md, rule 35), on a change it reloads the file, drops the NodeIds that are gone, and closes their open connections at once as refused.
   - It also rereads the file when an unknown NodeId connects, at most once per second (proposed). So an added line applies without a restart.
   - One task follows the file and owns its cache: it polls, and it answers each unknown NodeId's reread request. The connection check waits for that answer. Once the task ended, the check uses the cache alone and never waits.
14. The allowlist and the worker list persist across restarts and reboots (data dir below).
15. M1 has no `lattice unpair`. Remove a deck by deleting its line from the allowlist file. The deck is revoked within 2 s (proposed) of the change: new connections are refused and open ones close (rule 13). The device list replaces both files in M2.6.

### Later (M2.6 and beyond)

16. First launch of the first deck creates the device list and the content key. TBD: offer a recovery key at this step?
17. Worker install: `curl -fsSL [INSTALL_URL] | sh` installs `latticed` and `latticed-proc` once. It asks for the worker's relay and starts both daemons as user services (10-settings.md › Install). Pairing needs `latticed` running (D53). TBD: install URL and supported OS/arch list.
18. On success the pairing node appends `AddNode` to the device list and seals the content key to the new node. The list propagates P2P to all nodes.
19. Adding another deck: a trusted node runs `lattice pair`, and the new deck pastes the connect info. TBD: which trusted node pairs a new deck, and the screen on the new deck.
20. Each worker reports: name, OS, arch, hardware summary (`linux · x86_64 · 16 cores`, `linux · cuda 12.4 · 2×A100`).
21. Removing a node from any trusted deck appends `RemoveNode` and rotates the content key. All grants of that node end (including SSH access, see 08).

### Address changes (v1)

22. A paired peer's contact never updates in v1. When a worker changes its home relay, every deck must pair with it again. A relay key change or reinstall changes no contact and needs no action (D54, D65). A deck that changes its relay needs no re-pairing: its workers keep only its NodeId, and the deck dials them.

### Limits

Single instance of `latticed` and the deck: [11-control-socket.md](11-control-socket.md).

25. A pairing stream frame body is at most 4 KiB (proposed). A longer declared length makes the deck refuse the connection.

## Data

| Field | Example |
|---|---|
| node.id | ed25519 public key; text form: 64 lowercase hex digits (D48) |
| worker.name | `build-01` (default: the host name) |
| worker.name, deck name from a peer | Control characters become spaces. Unicode format characters (category Cf, such as U+202E) are dropped. Trimmed, then cut to 64 characters (proposed) |
| worker.monogram | `B1`: first and last character of the name, uppercased (proposed) |
| worker.os | `linux · x86_64` |
| worker.state | online · relay · offline |

### Pairing states (deck popup)

| State | UI | Exit |
|---|---|---|
| `Idle` | paste field, `Add` | `Add` → `Dialing` |
| `Dialing` | `pairing with worker…` | `PairOk` → `Paired`; an error code → `Ended(<code>)` |
| `Paired` | `paired · <worker name>` | terminal |
| `Ended` | the error code, paste field, `Add` | `Add` → `Dialing` |

Worker pairing states (`latticed`, in memory): `Open` (after `Pair`) → `Used` (after a valid `PairRequest`), `Expired` (after `PAIR_TTL`), or `Replaced` (by a new `Pair`).

| Timer | Value | Owner |
|---|---|---|
| `PAIR_TTL` | 300 s (proposed) | worker `latticed`: secret lifetime |
| `PAIR_TIMEOUT` | 15 s (proposed) | worker, end to end; deck, per connect |
| `pair_id` | UUID, 16 random bytes | worker: names the open pairing and its pair-key. Not stored after pairing |
| `deck_id` | the deck NodeId | deck: its id in `PairRequest`, a function of its public key (rule 11c) |
| pair-key | 32 random bytes | worker makes it, the user carries it; keys the `mac` of one `PairRequest`. Never stored, never on the wire |

### Contact

How peers reach a node (glossary; D54). One form for every node, relay or direct: the **address** `udp://<node id>@<host>:<port>`.

```rust
struct Contact { scheme: Scheme, node: NodeId, at: HostPort }
enum Scheme { Udp } // postcard tag 0; a later scheme is a new variant
```

- `node` is always the NodeId of the node addressed, never of a relay. The dialer pins it in TLS.
- `at` is where to send: the node's home relay (its **public address**, 02-connectivity.md, rule 17), or the node's own `ip:port` (relay `none`). The address does not say which; the dial rule finds out (02-connectivity.md, rule 19).
- The relay id is not part of the address: a relay has none (D65; 02-connectivity.md, rule 21).
- Wire form (postcard), in order: `scheme`, `node` (32 bytes), `host` (string), `port` (u16).
- `host` is canonical. It is either a DNS name or an IP literal.
  - DNS name: LDH labels (letters, digits, hyphen; 1–63 bytes; no leading or trailing hyphen), lower case, no trailing dot, at most 253 bytes.
  - IP literal: IPv4 dotted decimal without leading zeros, or IPv6 in RFC 5952 form.
  - A DNS name whose last label is all digits (`127.1`) is rejected. Port 0 is rejected. The decoder rejects any other host: `pair.invalid_code` in an invite, an invalid line in a file. Two contacts are equal when their canonical forms are equal.
- Text form, in files: `udp://<node id>@<host>:<port>`, node id as 64 lowercase hex digits. IPv6 literals are bracketed: `udp://<id>@[2001:db8::1]:7400`.
- UI form: `<host>:<port> · 7f3a…c91e` (`host:port` · first and last 4 hex digits of the node id).
- A relay URL (`udp://host:port`, 10-settings.md) has the same shape without the id: a relay has none (D65), and an `<id>@` form is refused.
- v1 has no address update. A worker that changes its home relay gets a new contact. Its decks then cannot reach it: pair again with a new invite (rule 22).

### Files

Implemented (M2.9, M2.13). `deck/settings.toml` holds only the Connectivity keys until the settings registry (M2.12).

Data dir: macOS `~/Library/Application Support/lattice`; Linux `$XDG_DATA_HOME/lattice`, else `~/.local/share/lattice`. `LATTICE_DATA_DIR` overrides it.

| File | Owner | Content |
|---|---|---|
| `worker/node.key` | `latticed` | 32 secret bytes, mode 0600. Any other size is an error (`worker.bad_key`); `latticed` never overwrites it |
| `worker/decks` | `latticed` writes; the user may edit or delete lines | allowlist: one deck per line, `<node id> <name>`. Source of truth (rule 13) |
| `worker/latticed.sock` | `latticed` | control socket ([11-control-socket.md](11-control-socket.md)), mode 0600 |
| `worker/packages/` | `latticed` | cached app packages |
| `worker/config.toml` | `latticed`; `lattice config` only with no daemon running (`install.sh` runs `lattice config set`) | worker config (10-settings.md › Worker config, rule 34) |
| `deck/node.key` | deck | 32 secret bytes, mode 0600 |
| `deck/workers` | deck only | worker list: one worker per line, `<contact> <name>`, contact in text form (D54). Migration: a line in the M2.9 form `<node id> <old contact> <name>` still reads. Its relay id is dropped (10-settings.md, rule 31b; D65). The next write uses the new form |
| `deck/settings.toml` | deck; the user may edit it while the deck is closed | `[user]` and `[device]` settings scopes until the `user/meta` Doc exists (10-settings.md, rule 11; proposed). The deck reads it at start. It writes it only for an editor write of `relay` or `direct` (10-settings.md, rules 29b and 29c) |

Lines starting with `#` and blank lines are ignored. The name is the rest of the line.
Writers write a temporary file in the same dir, sync it to disk, rename it over the old file, then sync the dir. The temporary file has mode 0600 and a unique name, `.<name>.<pid>.<n>.tmp`: it is created exclusively, and a name in use moves on to the next `n`. A failed write removes it. `worker/packages/` files follow the same rule. A crash can leave one behind: right after it takes the `flock`, `latticed` removes every such name in `worker/` and `worker/packages/`, and the deck in `deck/`. Only the lock holder writes there, so none is in flight.
`worker/decks`, `deck/workers` and `deck/settings.toml` each have one writing process. It serializes its writes, and holds the exclusive `flock` on its directory (`worker/`, `deck/`; 11-control-socket.md, rules 1–2). The deck writes `deck/settings.toml` from more than one thread (pins from the link, the editor from the UI): each write holds the exclusive `flock` on `deck/.settings.toml.lock` from its read to its rename (proposed). In `latticed`, the worker-files owner, which also owns `config.toml` (10-settings.md, rule 34), runs every allowlist write.
Runtime dir, one per user: `$XDG_RUNTIME_DIR/lattice` when `XDG_RUNTIME_DIR` is set, else `$TMPDIR/lattice-<uid>`, else `/tmp/lattice-<uid>`.

- It holds `proc.sock`. `LATTICE_PROC_SOCK` overrides its path.
- Both daemons resolve it the same way. Start them with the same `XDG_RUNTIME_DIR` and `TMPDIR`.
- The first process creates it with mode 0700. `latticed` refuses a dir that is a symlink, has another owner, or that others may open.
- `<uid>` keeps users apart where `$TMPDIR` is shared, as `/tmp` is on Linux.

### Addresses (relay `none`)

- `latticed` listens on `0.0.0.0:7441` by default.
- A deck listens on `0.0.0.0` with a port the OS picks.
- An advertised `ip` is the address of the interface that routes to the peer: the default route for the deck, the route to the deck for the worker. `LATTICE_ADVERTISE_IP` overrides it.
- The contact is then `udp://<node id>@<ip>:<port>`.
- Settings: worker `listen.addr`; deck `lattice.connectivity.listen_port` and `lattice.connectivity.advertise_ip` (10-settings.md).

### Network requirements (relay `none`)

- With worker relay `none`, pairing needs the deck to reach the worker's `ip:port` from the connect info (rule 6). It fails behind NAT with no mapping: `pair.timeout`.
- Verified case: an OpenVPN full tunnel with masquerade. A Linux worker could not dial back a Mac deck, while the deck reached the worker.
- Workarounds: the same LAN, a VPN route without masquerade, or an overlay such as ZeroTier. A worker relay removes the need: the deck reaches the worker through the worker's relay over UDP (D54). The deck itself needs no relay (D66).

## CLI

The `lattice` CLI runs on workers only: `lattice pair` and `lattice config` (10-settings.md). It never pairs or registers by itself; the running `latticed` does (D53, D66). No deck command exists: the deck is GUI-only.

1. `lattice pair [--name <worker name>]` sends one `Pair{name}` on the control socket (11-control-socket.md) and prints the connect info on stdout. It exits 0 at once. The worker name defaults to `name` in `config.toml`, else the host name. The pairing stays open until `PAIR_TTL`, whatever the CLI does.
2. `Failed{code}` prints the code and its hint (table below) and exits 1.
   - `connect()` fails: `worker.not_running`.
   - `connect()` succeeds, then the socket closes with no reply: `worker.busy` (11-control-socket.md, rule 11).

| Code | Where | Meaning, hint |
|---|---|---|
| `pair.invalid_code` | deck | Not valid connect info, or malformed. Copy it again from `lattice pair` |
| `pair.denied` | deck | The worker refused: wrong `mac`, used, expired, replaced, or no pairing open. Run `lattice pair` again |
| `pair.timeout` | deck | No `PairOk` within `PAIR_TIMEOUT` |
| `worker.not_running` | worker CLI | `latticed` is not running. Start it, then run the command again |
| `worker.busy`, `worker.already_running`, `deck.already_running`, `control.*` | worker CLI, start | Control socket and single instance: [11-control-socket.md](11-control-socket.md) › Codes |
| `relay.*`, `transport.identity_mismatch`, `transport.unreachable`, `transport.refused`, file write errors | both | Passed through |

### Control socket

`lattice pair` and `lattice config` talk to `latticed` over the worker control socket: [11-control-socket.md](11-control-socket.md).

## Invariants

Checks per [.rules/verification.md](../../.rules/verification.md). Tests of D66 (test names are the planned checks; they exist once D66 is implemented).

1. `ConnectInfo` and `Contact` round-trip, and `Contact` through its text form; trailing bytes, non-canonical base32, an input over 1024 bytes, and a non-canonical or invalid host fail. Check: tests `connect_info_roundtrips`, `connect_info_rejects_trailing_bytes`, `connect_info_has_no_prefix`, `contact_text_roundtrips`, `contact_rejects_a_non_canonical_host`, `connect_info_with_a_max_length_contact_fits_the_limit`.
2. The worker saves a deck only after a valid `mac`, and before `PairOk`. Check: test `worker_saves_before_pair_ok`.
3. One pair-key pairs at most one deck, under concurrent requests. Check: test `a_pair_key_is_single_use`.
4. Pairing frame decoding never panics on any bytes; a body over 4 KiB is refused unread. Check: proptest `pair_request_decode_never_panics`, test `a_pairing_frame_over_4_kib_is_refused_unread`.
5. The worker refuses an unknown NodeId with no open pairing at once. Check: test `an_unknown_node_without_a_pairing_is_refused`.
6. A refused pairing writes nothing on the worker. Check: test `a_refused_pairing_writes_nothing`.
7. A `PairRequest` whose `deck_id` differs from the TLS NodeId is refused and saves nothing, and the pair-key stays open. Check: test `a_deck_id_for_another_node_is_refused`.
8. A wrong `mac`, a wrong `pair_id` and an expired pair-key are refused; the first leaves the open pairing usable. Check: tests `a_wrong_mac_is_refused_and_leaves_the_pairing_open`, `an_unknown_pair_id_is_refused`, `an_expired_pair_key_is_refused`.
9. At most 8 pairing connections are served at once. Check: test `a_ninth_pairing_connection_is_refused`.
10. A deleted allowlist line is refused within 2 s and never written back; open connections of that deck close. Check: tests `a_deleted_allowlist_line_is_refused_and_never_rewritten`, `a_deleted_allowlist_line_closes_open_connections`.
11. The mac is a function of `pair_id`, `deck_id`, `name` and the pair-key: changing any one fails it. Check: test `the_mac_covers_every_field` (`lattice-conn`).
12. A `deck/workers` line in the M2.9 form reads as the same worker and contact `host:port`, and its relay id is dropped. Check: tests `an_m2_9_worker_line_still_reads`, `an_m2_9_relay_id_is_dropped`.
13. Only the pairing owner changes the open pairing. A request in flight under a replaced pairing is refused. The owner answers commands while every pairing connection is in flight. Check: tests `a_replaced_pairing_refuses_a_request_in_flight`, `the_owner_answers_commands_while_connections_are_in_flight`.
14. Only the follow task rereads `worker/decks` (rule 13). An unknown NodeId's check waits for its reread, and never waits once that task ended. Check: type (`AllowlistFollower` owns the cache; clippy `disallowed_types`), tests `a_reread_request_answers_after_the_follower_read_the_file`, `an_unknown_node_rereads_the_file_at_most_once_per_second`, `permits_never_hangs_once_the_follower_ended`.
15. Concurrent allowlist writes in `latticed` each land, and no temporary file stays. Check: tests `concurrent_adds_keep_every_deck_and_leave_no_temporary_file`, `writes_in_flight_get_unique_temporary_names`, `a_dropped_temporary_file_is_removed_and_the_target_stays`.
16. The pair-key never appears in `Debug` output or logs. Check: test `the_pair_key_is_redacted_in_debug`.

## UI

Design system: patterns.md › Add worker; components.md › Invite command. TBD: the canvas and both files still describe the deck-issued invite (a code to copy); redraw them through `design-change.md` (the canvas is out of this change).
The deck has one active worker (rules 9–13). The rail picks it.

Add worker dialog (desktop deck):

1. The rail shows one entry per paired worker: its monogram and its link state glyph (02-connectivity.md, Link states).
2. `+` on the worker rail opens a popup: a paste field, `Add`, and a status line. It has no code to copy.
3. Close and `Escape` hide the popup. An `Add` in flight continues while the popup is hidden (proposed).
4. The status follows Data › Pairing states (deck popup): `pairing with worker…`, `paired · <name>`, or the error code.
5. The paste field takes the connect info printed by `lattice pair` on the worker. `Add` parses it, then dials (rule 5).
6. `Add` on a worker that is already paired replaces its line, by NodeId (rule 11).
7. On `paired · <name>` the deck links to that worker: it is the most recently paired one.
8. With no paired worker, the workspace shows "No worker yet." and `Add worker`, which opens the dialog.

Active worker (desktop deck, proposed):

9. On start the active worker is the most recently paired one. With no paired worker there is none.
10. A press on a rail entry makes that worker active. Without a link to it, the deck links to it as in rule 7. A press on the active entry changes nothing.
11. The workspace shows the active worker's sessions. `+ Session` and the `+` menu create on it (03-sessions.md, rule 1).
12. The active entry shows selected (components.md › Worker rail). No other entry does.
13. Each worker keeps its own tabs and panes, in its `worker/workspaces` stream (proposed; architecture/02-sync.md › Shared UI state). A switch shows the other worker's tree and hides the old one. It closes no link and drops nothing: no resubscribe, no reload, no reattach. Every connected worker's stream and viewers stay live (03-sessions.md › Remote view). When a worker turns active again, its tabs show as the worker holds them now, with the same focus from the deck. Reattach runs on each worker's link-up, in the background, not on a switch (03-sessions.md, rule 22). The Settings tab is the deck's, not a worker's: it stays across a switch (10-settings.md, rule 16).
TBD: does the deck link to every paired worker at start, or only to the ones made active since?
TBD: `⌘1–9` selects a rail entry (components.md › Worker rail); same rule as a press?

Canvas: "Desktop — Add worker · invite flow · no worker · link states". The simulator runs the same flow.
TBD: iOS adds a worker the same way. The canvas shows a proposed sheet ("Mobile — Add worker"); confirm it (patterns.md › Mobile)?

## Open questions

- TBD: worker rename flow.
- TBD: count `PairRequest` attempts per secret? Rule 4 bounds time per connection and concurrent connections, not the total number.
- TBD: recovery when every deck is lost.
