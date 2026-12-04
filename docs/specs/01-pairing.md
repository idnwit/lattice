# 01 — Pairing and identity

Status: draft
Owns: first-device setup, pairing workers and decks, removing nodes (user-facing flow), the invite code, `Contact`, the allowlist and worker list files, the `lattice add-deck` CLI.
Crypto and data model: [architecture/03-identity-security.md](../architecture/03-identity-security.md).

## Summary

There is no server account. The user's identity is a signed device list held by every node (M2.6).
A deck adds a worker with an **invite**. The deck shows a code, and the user gives it to `lattice add-deck` on the worker. The worker's `latticed` then calls the deck back.
Only the process that holds a node key pairs: the deck GUI and the running `latticed` (D53). One round trip: `PairRequest` → `PairOk`.
Both sides end up holding the other's public key, each learned over a channel the other cannot fake (D47).

## Behavior

### Invite flow (D47, D53)

Implemented (M2.9) in `lattice-sync-proto`, `lattice-deck-core`, `lattice-deck`, `lattice-worker`, `latticed` and `lattice`. The address form and the deck relay follow D54 (ROADMAP M2.13).

1. `Add worker` on a deck (the `+` at the end of the worker rail) creates an invite. It holds the deck contact (which names the deck NodeId) and a 32-byte one-time secret from the OS RNG. Only the deck GUI makes invites. It holds one invite, in memory.
2. The invite moves through the states in Data › Invite states. The deck shows the code only in `Waiting`. It enters `Waiting` once it has a contact: registered at its home relay (`lattice.connectivity.relay`, 10-settings.md), or relay `none` (02-connectivity.md, rule 18). Only a relay id error (`relay.id_changed`, `relay.no_id`) ends the invite with its code. A relay timeout keeps it in `Registering`, retrying, until `INVITE_TTL`.
3. `+` while `Waiting` shows the same invite. `New invite` replaces it; the old secret stops working at once. The deck enforces `INVITE_TTL` = 300 s; then the invite ends `expired`. The code carries no expiry.
3a. One task owns the invite: the task that serves pairing connections (`.rules/architecture.md` › Ownership: no locks). Other tasks set or change it only by command, each with a oneshot reply.
   - The command queue holds `INVITE_COMMANDS` = 4 commands (proposed). A command on a full queue waits for room; none is dropped.
   - A pairing request is checked against the invite current when its `PairRequest` arrives. A request in flight under a replaced invite meets the new secret.
   - Once the serving task ends, every command fails at once with `deck.pairing_endpoint`, and the invite ends with that code.
4. While `Waiting`, the deck serves a pairing connection from any NodeId, known or not. So a paired worker can pair again, for example with a new contact. Outside `Waiting`, it serves no pairing and closes connections from unknown NodeIds at once as refused.
   - Each pairing connection must deliver `PairRequest` within `PAIR_TIMEOUT`, else the deck refuses it.
   - The deck serves at most 8 pairing connections at once (proposed). It refuses extra ones at once.
   - The secret check is atomic and compares in constant time: the first valid request wins.
5. The user runs `lattice add-deck` on the worker and gives it the code on stdin (CLI rules 1–3). The running `latticed` does the rest, as one task with one deadline, `PAIR_TIMEOUT` = 15 s (proposed). The deadline covers its own registration, the deck-relay registration, the handshake, and the exchange.
6. `latticed` sends `PairRequest` only once it has its own contact: registered at its home relay, or relay `none`. Still unregistered at the deadline, it fails with the registration's code (`relay.timeout`, `relay.id_changed`, …) and dials nothing.
7. `latticed` dials the deck at the contact from the invite and pins the deck NodeId from it. The dial rule decides whether `host:port` is a relay or the deck itself (02-connectivity.md, rule 19; architecture/01-transport.md › Connect sequence). Any other deck key aborts the dial (`transport.identity_mismatch`). From D64 the link handshake (Noise_IK on the deck NodeId from the invite) checks the deck before QUIC, and TLS checks it again (architecture/16-link-handshake.md).
8. The worker's first and only frame is `PairRequest{secret, name, contact}`. The deck takes the worker NodeId from the TLS handshake, never from a message. A `contact` that names another NodeId is refused as rule 10 says.
9. A valid, unused secret while `Waiting`: the deck saves (worker NodeId, contact, name) to its worker list, replacing a line with the same NodeId. Then it marks the invite `Paired`, sends `PairOk{deck name}`, and finishes its stream. It never closes a successful pairing connection: a close could drop the unsent `PairOk`. It waits `RECONNECT_FIRST` (500 ms), then dials the worker as a normal link (02-connectivity.md, rules 7–10).
10. Any other request: the deck closes the connection as refused. A wrong secret leaves the invite `Waiting`. On a refusal the worker fails with `pair.denied` and writes nothing. No `PairOk` by the deadline: `pair.timeout`.
11. On `PairOk` the worker adds the deck NodeId and name to its allowlist (rule 13), then closes the connection with the generic close code. It answers the CLI `Paired`.

Commit order and its cost: the deck saves before `PairOk`, the worker on `PairOk`. A lost `PairOk`, or a worker that dies between the two saves, leaves the deck listing a worker that refuses it (`transport.refused`). No access is granted to anyone: availability only. Fix: pair again; the deck replaces the line by NodeId.

Why it is safe without a PAKE: the deck key reaches the worker through the user's own copy and paste. The worker key reaches the deck inside a TLS session pinned to that deck key, next to a secret only the invite holds. A network attacker sees neither the secret nor a key it can swap.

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
18. On success the inviter appends `AddNode` to the device list and seals the content key to the new node. The list propagates P2P to all nodes.
19. Adding another deck: a trusted deck shows the invite, the new deck runs it. TBD: the command or screen on the new deck.
20. Each worker reports: name, OS, arch, hardware summary (`linux · x86_64 · 16 cores`, `linux · cuda 12.4 · 2×A100`).
21. Removing a node from any trusted deck appends `RemoveNode` and rotates the content key. All grants of that node end (including SSH access, see 08).

### Address changes (v1)

22. A paired peer's contact never updates in v1. When a worker changes its home relay, every deck must pair with it again. A relay key rotation changes no contact (D54); the dialer's pin reports `relay.id_mismatch` until the user re-pins. A deck that changes its relay needs no re-pairing: its workers keep only its NodeId, and the deck dials them.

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

### Invite states (deck)

| State | UI | Exit |
|---|---|---|
| `Registering` | `registering…`, no code shown | `REG_OK` or relay `none` → `Waiting`; relay id error → `Ended(<code>)`; `INVITE_TTL` → `Ended(expired)` |
| `Waiting` | code, `Copy`, `waiting for worker…` | valid `PairRequest` → `Paired`; `INVITE_TTL` → `Ended(expired)` |
| `Paired` | `paired · <worker name>` | terminal |
| `Ended` | `expired` or the error code, `New invite` | terminal |

| Timer | Value | Owner |
|---|---|---|
| `INVITE_TTL` | 300 s | deck |
| `PAIR_TIMEOUT` | 15 s (proposed) | worker task, end to end; deck, per connection |

### Invite code

`lattice1:` followed by RFC 4648 base32 of the postcard-encoded `Invite`, lower case, no padding. Decoding ignores case. It accepts only canonical base32: a length that ends on a whole byte and zero spare bits. It rejects trailing bytes after the `Invite`.

| # | Field | Type |
|---|---|---|
| 1 | contact | `Contact` of the deck (below); its NodeId is the deck to dial and pin |
| 2 | secret | 32 bytes, one use |

The secret is a secret: it never goes into logs, `argv`, or the control socket's logs (`.rules/engineering.md`, Security).
The postcard enum tags of the removed `PairDenied` and `PairDone` messages stay reserved and are never reused.
The layout changed in place twice (D53, D54): the prefix stays `lattice1:`. An older code fails with `pair.invalid_code`; there is no backward compatibility (the project is early).

### Contact

How peers reach a node (glossary; D54). One form for every node, relay or direct: the **address** `udp://<node id>@<host>:<port>`.

```rust
struct Contact { scheme: Scheme, node: NodeId, at: HostPort }
enum Scheme { Udp } // postcard tag 0; a later scheme is a new variant
```

- `node` is always the NodeId of the node addressed, never of a relay. The dialer pins it in TLS.
- `at` is where to send: the node's home relay (its **public address**, 02-connectivity.md, rule 17), or the node's own `ip:port` (relay `none`). The address does not say which; the dial rule finds out (02-connectivity.md, rule 19).
- The relay id is not part of the address. The dialer pins it on first contact, keyed by relay `host:port` (02-connectivity.md, rule 21).
- Wire form (postcard), in order: `scheme`, `node` (32 bytes), `host` (string), `port` (u16).
- `host` is canonical. It is either a DNS name or an IP literal.
  - DNS name: LDH labels (letters, digits, hyphen; 1–63 bytes; no leading or trailing hyphen), lower case, no trailing dot, at most 253 bytes.
  - IP literal: IPv4 dotted decimal without leading zeros, or IPv6 in RFC 5952 form.
  - A DNS name whose last label is all digits (`127.1`) is rejected. Port 0 is rejected. The decoder rejects any other host: `pair.invalid_code` in an invite, an invalid line in a file. Two contacts are equal when their canonical forms are equal.
- Text form, in files: `udp://<node id>@<host>:<port>`, node id as 64 lowercase hex digits. IPv6 literals are bracketed: `udp://<id>@[2001:db8::1]:7400`.
- UI form: `<host>:<port> · 7f3a…c91e` (`host:port` · first and last 4 hex digits of the node id).
- A relay URL (`udp://[<relay id>@]host:port`, 10-settings.md) has the same shape. There the target is the relay, so the id is the relay id, and it is optional.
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
| `deck/workers` | deck only | worker list: one worker per line, `<contact> <name>`, contact in text form (D54). Migration: a line in the M2.9 form `<node id> <old contact> <name>` still reads. Its relay id seeds the `lattice.connectivity.relay_id` entry of that `host:port`, unless one exists (10-settings.md, rule 31b). The next write uses the new form |
| `deck/settings.toml` | deck; the user may edit it while the deck is closed | `[user]` and `[device]` settings scopes until the `user/meta` Doc exists (10-settings.md, rule 11; proposed). The deck reads it at start. It writes it only to add or remove a relay id pin (10-settings.md, rules 31 and 31a) and for an editor write of `relay` or `direct` (rules 29b and 29c) |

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

- With deck relay `none`, pairing needs the worker to open a new UDP flow to the deck's advertised `ip:port` (rule 7). It fails behind NAT, or behind a VPN with no return route: `pair.timeout`.
- Verified case: an OpenVPN full tunnel with masquerade. A Linux worker could not dial back a Mac deck, while the deck reached the worker.
- Workarounds: the same LAN, a VPN route without masquerade, or an overlay such as ZeroTier. A deck relay removes the need: both sides only reach the deck's relay over UDP (D54).
- TBD: when the dial-back fails, should the deck fall back to dialing the worker?

## CLI

The `lattice` CLI runs on workers only: `lattice add-deck` and `lattice config` (10-settings.md). It never pairs or registers by itself; the running `latticed` does (D53). No deck command exists: the deck is GUI-only.

1. `lattice add-deck [--name <worker name>]` reads the invite code only from stdin, never from an argument (`argv` shows in `ps`). Run alone on a tty, it prompts `Invite code:`. From a pipe it reads the first line: `echo <code> | lattice add-deck`. `echo` is a shell builtin, so the code stays out of `ps`, but the pipe form lands in shell history. The exposure is bounded: the code works once, for at most 300 s, and only the same uid can reach `latticed`'s socket. Use the prompt to keep it out of history. The worker name defaults to `name` in `config.toml`, else the host name.
2. It sends one `AddDeck` on the control socket (11-control-socket.md), prints `pairing with deck <first and last 4 hex digits> via <host:port>…` (`host:port` of the deck's contact), and waits for the reply.
3. `Paired` prints `paired with deck "<name>" at <contact>` (UI form) and exits 0. `Failed{code}` prints the code and its hint (table below) and exits 1.
   - `connect()` fails: `worker.not_running`.
   - `connect()` succeeds, then the socket closes with no reply: `worker.busy` (11-control-socket.md, rule 11).

| Code | Where | Meaning, hint |
|---|---|---|
| `pair.invalid_code` | worker | Not a `lattice1:` code, or malformed. Copy it again |
| `pair.denied` | worker | The deck refused: wrong secret, used, expired, replaced, or no invite open. Make a new invite |
| `pair.timeout` | worker | No `PairOk` within `PAIR_TIMEOUT` |
| `pair.expired` | deck UI | `INVITE_TTL` passed |
| `worker.not_running` | worker CLI | `latticed` is not running. Start it, then run the command again |
| `worker.busy`, `worker.already_running`, `deck.already_running`, `control.*` | worker CLI, start | Control socket and single instance: [11-control-socket.md](11-control-socket.md) › Codes |
| `relay.*`, `transport.identity_mismatch`, `transport.unreachable`, file write errors | worker | Passed through |

### Control socket

`lattice add-deck` and `lattice config` talk to `latticed` over the worker control socket: [11-control-socket.md](11-control-socket.md).

## Invariants

Checks per [.rules/verification.md](../../.rules/verification.md). Implemented: all.

1. `Invite` and `Contact` round-trip through the code, and `Contact` through its text form; trailing bytes, non-canonical base32, and a non-canonical or invalid host fail. Check: proptests `invite_code_roundtrips`, `contact_text_roundtrips`, tests `invite_code_rejects_trailing_bytes`, `contact_rejects_a_non_canonical_host`, `an_invite_with_a_non_canonical_host_is_invalid`, `an_invite_code_with_stray_bits_is_malformed`.
2. The deck saves a worker only after a valid secret, and before `PairOk`. Check: test `deck_saves_before_pair_ok`.
3. One secret pairs at most one worker, under concurrent requests. Check: tests `pair_secret_is_single_use` (`lattice-deck-core` invite and pair modules).
4. Pairing frame decoding never panics on any bytes; a body over 4 KiB is refused unread. Check: fuzz target `pair_request_decode` (`fuzz/`, seeds in `fuzz/seeds/pair_request_decode/`), proptest `pair_request_decode_never_panics`, test `a_pairing_frame_over_4_kib_is_refused_unread`.
5. The deck refuses an unknown NodeId outside `Waiting` at once. Check: test `an_unknown_node_outside_waiting_is_refused`.
6. A refused pairing writes nothing on the worker. Check: test `a_refused_pairing_writes_nothing_on_the_worker`.
7. While `Waiting`, a paired worker can pair again. Check: test `a_known_worker_can_pair_again`.
8. An `AddDeck` with a maximum-length `Contact` (253-byte host) fits the 1024-byte code limit. Check: tests `an_add_deck_with_a_max_length_contact_fits`, `an_invite_with_a_max_length_contact_fits_the_code_limit`.
9. At most 8 pairing connections are served at once. Check: test `a_ninth_pairing_connection_is_refused`.
10. A deleted allowlist line is refused within 2 s and never written back; open connections of that deck close. Check: tests `a_deleted_allowlist_line_is_refused_and_never_rewritten`, `a_deleted_allowlist_line_closes_open_connections`.
11. A `PairRequest` whose contact names another NodeId than the TLS key is refused and saves nothing. Check: test `a_contact_for_another_node_is_refused`.
12. A `deck/workers` line in the M2.9 form reads as the same worker and contact `host:port`, and its relay id seeds the pin. Check: tests `an_m2_9_worker_line_still_reads`, `an_m2_9_relay_id_seeds_the_pin`.
13. Only the serving task changes the invite (rule 3a). A request in flight under a replaced invite is refused with the old secret. The owner answers commands while every pairing connection is in flight. No invite command waits forever once that task ended. A `Paired` dialog never shows a later `Ended`. Check: type (`serve_pairings` owns `PairingServer`; clippy `disallowed_types`), tests `a_replaced_invite_refuses_a_request_in_flight_with_the_old_secret`, `the_owner_answers_while_every_connection_is_in_flight`, `calls_fail_and_never_hang_once_the_owner_ends`, `a_full_queue_waits_for_the_owner`, `a_paired_invite_never_shows_ended`.
14. Only the follow task rereads `worker/decks` (rule 13). An unknown NodeId's check waits for its reread, and never waits once that task ended. Check: type (`AllowlistFollower` owns the cache; clippy `disallowed_types`), tests `a_reread_request_answers_after_the_follower_read_the_file`, `an_unknown_node_rereads_the_file_at_most_once_per_second`, `permits_never_hangs_once_the_follower_ended`.
15. Concurrent allowlist writes in `latticed` each land, and no temporary file stays. Writes in flight never share a temporary file. The lock holder removes crash leftovers at start. Check: tests `concurrent_adds_keep_every_deck_and_leave_no_temporary_file`, `writes_in_flight_get_unique_temporary_names`, `a_dropped_temporary_file_is_removed_and_the_target_stays`, `stale_temporary_files_are_removed_under_the_lock`, `leftovers_are_removed_at_start`, `leftovers_are_removed_when_the_deck_locks_its_dir`.

## UI

Design system: patterns.md › Add worker; components.md › Invite command.
The deck has one active worker (rules 9–13). The rail picks it.

Add worker dialog (desktop deck):

1. The rail shows one entry per paired worker: its monogram and its link state glyph (02-connectivity.md, Link states).
2. `+` opens the dialog. It makes an invite unless one is still `Waiting`; then it shows that one again.
3. Close and `Escape` hide the dialog. The invite stays open until it pairs or ends.
4. The status follows Data › Invite states: `registering…`, `waiting for worker…`, `paired · <name>`, `expired`, or the error code. There is no `pairing…` state.
5. `Copy` copies `echo <code> | lattice add-deck` (proposed), so the code never appears in `argv`. It may land in shell history (CLI rule 1).
6. `New invite` shows once the invite ended, and next to a `Waiting` invite. It replaces the invite.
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
- TBD: count `PairRequest` attempts per invite? Rule 4 bounds time per connection and concurrent connections, not the total number.
- TBD: recovery when every deck is lost.
