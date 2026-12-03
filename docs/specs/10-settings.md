# 10 — Settings

Status: draft
Owns: the settings registry, scopes and precedence, the settings editor, the worker config file and its `worker/config` stream, the `lattice config` CLI, the relay prompt, release channels and per-binary updates of `install.sh`.
Implemented (M2.11, partial): Worker config, CLI, and Install, in `lattice-control`, `latticed`, `lattice`, and `install.sh`. The first-contact pin (rules 39–40) landed with M2.8. The deck reads its Connectivity keys `relay` and `relay_id` from `deck/settings.toml` and writes the pin (M2.13, rules 29a–29b). The editor write of `relay` and `direct` (rule 29c) is in `lattice-deck-core`. The Mac deck shows Settings › Connectivity as a tab, applies edits live, and runs Test relay and Re-pin (`lattice-deck`, rules 16–31). Planned: the registry, the other sections, and the `worker/config` stream (rule 15).
Link behavior and relay status: [02-connectivity.md](02-connectivity.md). Relay mechanism: [architecture/01-transport.md](../architecture/01-transport.md). Decision: D51.

## Summary

Every setting comes from a registered schema: the platform's (`lattice.*`) or an app's (`app.toml` `[settings]`).
A value lives in one scope. Precedence: device (This deck) > user (synced) > default. Worker settings live on the worker, in its config file.
The deck edits settings in a Settings tab. The worker edits its file with `lattice config`.

## Behavior

### Registry

1. Every setting has a schema in the registry. A key without a schema is never applied.
2. Platform keys use the namespace `lattice.` (`lattice.connectivity.relay`). Each app declares its keys in `app.toml` `[settings.<name>]` (architecture/06-apps.md, Manifest). Its namespace is its app id (`dev.lattice.terminal.font_size`).
3. A key name segment matches `[a-z][a-z0-9_]*` (proposed).
4. Schema fields: see Data › Schema fields. `type`, `default`, `scope`, `title`, and `description` are required.
5. The host validates every write against the schema before it stores it. An invalid value is not stored. The editor row shows the error inline.
6. A write equal to the value of the next scope down removes the key from the scope. So a scope holds only keys that differ from the next scope down.
7. A stored value that fails its schema (written by a deck with another schema, or a removed key) is not applied. Resolution falls to the next scope down. The editor flags the row with `settings.invalid` or `settings.unknown_key`, and keeps the value.
8. An app reads only its own namespace, as resolved values, through a host call. TBD: name and signature of the host call (ABI v0 has no imports, architecture/06-apps.md › Runtimes)?
9. An app gets a notification when a resolved value in its namespace changes.

TBD: runners run on workers, which do not hold the user `Doc`. Does a runner read settings (for example `scrollback_lines`), and how do they reach the worker?

### Scopes

10. Scopes, highest first: `device` (This deck, local, not synced), `user` (synced to all the user's decks through the `user/meta` Doc, E2E; architecture/02-sync.md), `default` (the schema).
11. Until the `user/meta` Doc exists (ROADMAP M2.6), the user scope is stored on the deck and does not sync. Both scopes live in `<data dir>/deck/settings.toml`, in tables `[user]` and `[device]` (proposed). Writers follow the file rules of 01-pairing.md › Files. The scope note reads `Not synced yet` (proposed).
12. Resolution: the first scope that holds a valid value wins.
13. A schema `scope` of `user` allows a value in `user` and an override in `device`. A schema `scope` of `device` allows `device` only.
14. A schema `scope` of `worker` is platform-only. Its value lives on that worker, in its config file (Worker config). The v1 deck shows it read-only with the hint "Edit on the worker: `lattice config set <key> <value>`".
15. The worker publishes its resolved config as the worker-owned `State` stream `worker/config` (architecture/02-sync.md). It holds: each key with its value and source (`flag`, `env`, `file`, `default`), plus `read_at`, the time `latticed` last read the file. Decks subscribe to it. The source line `from <path> · read 12s ago` comes from `read_at`.

### Editor (deck)

16. Settings opens as a tab, as a file tab does. A second open focuses the existing Settings tab (proposed).
17. Entry points: `⌘,`, `⌘K` → "Settings", and the gear button at the bottom of the worker rail.
18. The gear button sits below a divider, pinned to the rail bottom. While the Settings tab is active it shows one step lighter surface (`bg/2`) and a 2px left bar in `fg/muted` (≥ 3:1 on `bg/0`). It never uses `accent`.
19. Header: search field, scope picker (`User` | `This deck`), and `{}` (TOML view).
20. Search matches key id, title, and description, ignoring case. The token `@modified` keeps only modified rows. Search spans the whole tree.
21. The scope picker selects the scope that edits write to. `This deck` rows show the device value over the user value. Worker nodes show `worker · <name>`, read-only.
22. Tree: Appearance, Keyboard, Connectivity, Workers › one node per paired worker, Apps › one node per app that declares settings. The selected node shows a 2px `fg/muted` left bar. The bar turns `accent` only while the tree has keyboard focus.
23. Row: title, key id (mono), description, control. The control follows the type (Data › Types).
24. Modified row (the selected scope holds the key, rule 6): a 2px left bar in `fg/muted` and the text label `modified · default <value>`, plus reset `↺`. The text carries the meaning; no state hue. Reset removes the key from the selected scope.
25. Invalid input: the value is not stored (rule 5). The row shows the error code and a message under the control. The previous value stays in effect.
26. `{}` opens a TOML view of the selected scope as a new tab. It is read-only in v1 (owner's choice, D51). Until M2.6 the user-scope view reads `deck/settings.toml` (rule 11). It renders the stored scope; it is not a file on disk.
27. Every editor action has a chord: [09-keyboard.md](09-keyboard.md) › Settings.
28. Mobile: a list of sections, then drill-down pages. Rows are at least `row/touch` (44px). No TOML view.

TBD: the mobile entry point to Settings (sessions drawer?).

### Connectivity (deck)

| Key | Type | Default | Scope | Meaning |
|---|---|---|---|---|
| `lattice.connectivity.relay` | string, pattern `udp://[<64 hex>@]<host>:<port>` or `none`; host canonical (01-pairing.md › Contact) | `none` | user, device override | Home relay of this deck: its own contact point, for invites and pairing (02-connectivity.md, Relay). A link to a worker takes that worker's path (02-connectivity.md, rule 19c) |
| `lattice.connectivity.relay_id` | `map<string,string>`, relay `host:port` → 64 hex digits | empty | device | Relay ids pinned on first contact: the home relay's and each worker relay's the deck dialed through (D54). Read-only, with `Re-pin` |
| `lattice.connectivity.direct` | bool | `true` | user, device override | Upgrade a link to a direct path by hole punching (02-connectivity.md, rule 2). Off: no direct path at all (owner). Links stay on a relay, and the relay you dial through still sees your IP. A worker without a relay is unreachable. With relay `none` too, this deck has no path (rule 30a) |
| `lattice.connectivity.advertise_ip` | optional string, IP address | empty = auto | device | IP offered for the direct path. `LATTICE_ADVERTISE_IP` overrides it |
| `lattice.connectivity.listen_port` | optional int 1024–65535 | empty = the OS picks | device | Local UDP port |

29. Every relay URL, from any source (worker file, `--relay`, `LATTICE_RELAY`, deck setting), uses the canonical host of 01-pairing.md › Contact. Pins and URLs compare by canonical `host:port`. A non-canonical host fails with `config.invalid_value` (worker) or `settings.pattern_mismatch` (deck). The deck pin is keyed by the relay it pins. For each relay it registers at, home or a worker's, the deck uses the entry of `lattice.connectivity.relay_id` whose `host:port` equals that relay's (D54). An id inside the relay URL always wins over the map for the home relay.
29a. The deck reads `relay` and `relay_id` from `deck/settings.toml` at start: `[device]` over `[user]` over the default (rules 11–12). TOML dotted keys name the setting (`lattice.connectivity.relay = "udp://relay.example.com:7400"`). A change of the resolved `relay` applies live, between `none` and a relay too (owner; proposed). The deck re-registers at the new relay at once; a change to `none` ends the home registration. Links that ran through the old home registration stall briefly, then redial (02-connectivity.md, rule 20a). Sessions stay on the workers. TBD: does the deck watch `deck/settings.toml` for hand edits, as `latticed` watches its file (rule 35)?
29b. A value that fails its schema is not applied (rule 7): the deck logs `settings.pattern_mismatch` or `settings.invalid` and resolves the next scope down. A file that is not TOML is logged as `settings.parse`, and every key takes its default (proposed). The deck writes the file only to add or remove a pin (rules 31 and 31a) and for an editor write (rule 29c), and never while it cannot parse it.
29c. The editor writes `relay` and `direct` to `deck/settings.toml`, in the table of the selected scope: `[user]` or `[device]` (rules 11 and 21; proposed). A write follows rule 6, keeps every other key and table, and follows the file rules of 01-pairing.md › Files. An invalid value is never written (rule 5). The deck writes the dotted key `lattice.connectivity.<key>` under the scope header. A key held in another form (a `[user.lattice.connectivity]` table, an inline table) is left to the user: the write fails with `settings.invalid`, and the file stays (proposed).
30. The Connectivity page starts with the read-only Status block (02-connectivity.md, Relay status) and a secondary `Test relay` button. Test relay states: 02-connectivity.md, rule 28.
30a. `relay` = `none` together with `direct` = `false` is allowed, and the write is stored (owner; proposed). The deck then has no path: no relay and no direct path. The Status block Registration row shows `no connection` in `error` with the error square, so shape and hue both carry the state (02-connectivity.md, rule 25a). The Contact row reads `— none`. A notice names the cause and the fix: set a home relay, or turn `direct` on. Links to workers without a relay show `no connection`.
31. Only the relay id pin writes `relay_id` (02-connectivity.md, rule 21). The editor shows only the entry of the current relay. TBD: show the worker relays' entries too, each with its own `Re-pin`? `Re-pin` removes the entry of the current relay; the next contact pins again (01-transport.md, Relay rule 25).
31a. Re-pin of a worker's relay. A link that fails with `relay.id_mismatch` offers `Re-pin` (02-connectivity.md, rule 23). It removes the `relay_id` entry of that worker's contact `host:port`. The next dial pins again on first contact (02-connectivity.md, rules 21 and 21a). A re-pin changes no contact: the worker stays paired. The deck also removes an entry itself when a direct dial wins at its `host:port` (02-connectivity.md, rule 19a). Implemented: the removal (`lattice-deck-core`, `remove_pin`). TBD: where does `Re-pin` show (status bar, worker card, or the Settings entry list), and how does it look? It needs a design change (`.rules/design-change.md`).
31b. Migration: a `deck/workers` line in the M2.9 form holds the worker relay's id in its old contact. Reading it adds that id as the entry of that `host:port`, unless an entry exists (01-pairing.md › Files).

TBD: entries no `deck/workers` line and no home relay use stay. Drop them, and when (on start, on worker removal)?

The relay default is `none` until a public relay exists. TBD: public relay host, and does the default then change?
Known limitation (owner): an invite open across a deck relay change is not handled. It stays open with the old contact. A worker that uses it fails with `transport.unreachable` (cannot connect); the user makes a new invite.
Known limitation (owner): links on the old home registration get no special handling. They behave as the transport does: they stall, then redial (rule 29a).

### Worker config

32. File: `<data dir>/worker/config.toml` (data dir: [01-pairing.md](01-pairing.md) › Files). `LATTICE_CONFIG` overrides the path.
33. Precedence per key: flag > environment > file > default. A key without a flag or an environment variable skips that step.
34. A running `latticed` is the only writer of `config.toml`. The CLI changes it through the control socket (`ConfigSet`, `ConfigReset`, `ConfigReplace`; 11-control-socket.md › Messages).
   - The CLI writes the file itself only while it holds the exclusive `flock` on the `worker/` directory. It creates `worker/` (mode 0700) if missing, refuses a symlink or a dir owned by another user, then opens it as a directory and locks it (11-control-socket.md, rule 1 step 1). Holding the lock proves no daemon runs.
   - `connect()` fails and the lock is taken (a daemon is starting or stuck): `worker.busy`. The CLI never falls back to writing.
   - `connect()` succeeds but the socket closes with no reply: `worker.busy`.
   - `install.sh` never locks or writes `config.toml` itself (rule 51).
   - Every writer writes a temporary file in the same dir, syncs it, then renames it over the old file, then syncs the dir (01-pairing.md › Files).
   - Inside `latticed`, one task owns the file: the worker-files owner. Control requests, reloads (rule 35) and the pin (rule 39) reach it as commands on a bounded queue. It runs them one at a time, in queue order. Once it ended, every request fails at once and none waits; the CLI then reports `worker.busy`. An ended owner (a panic, for example) never comes back, so `latticed` logs `worker.files_ended` (proposed) and exits non-zero; its service manager restarts it (rule 55).
35. `latticed` watches the file. A changed `relay.addr` applies live: `latticed` re-registers at the new relay, no restart. A changed `listen.addr` needs a restart (proposed); `latticed` logs `config.restart_needed`.
36. A file that fails to parse or validate at start makes `latticed` exit with the error code. On a live reload, `latticed` keeps the last valid values and logs the code (proposed).
37. The worker pin is keyed by the relay it pins: `relay.id` plus `relay.pinned_for = "host:port"`. `latticed` uses the pin only when `relay.pinned_for` equals the `host:port` of the resolved relay URL, from any source (flag, environment, file, live reload). Otherwise it ignores the pin and pins again on first contact.
38. An id inside the relay URL (`udp://<id>@host:port`) is an explicit pin and always wins. `latticed` then never writes `relay.id`.
39. `latticed` writes `relay.id` and `relay.pinned_for` when it pins a relay id (02-connectivity.md, rule 21).
40. On `relay.id_changed`, `latticed` logs the code and the hint `re-pin with lattice config reset relay.id; paired decks keep working` (01-pairing.md, rule 22). When `relay.addr` names the id (rule 38), the hint is instead `the id in relay.addr is not this relay's: is it a node address? a relay URL names the relay id`. Paired decks must pair again only when `relay.addr` names another relay (rule 43).

| Key | Flag | Environment | Default | Meaning |
|---|---|---|---|---|
| `relay.addr` | `--relay` (proposed) | `LATTICE_RELAY` | `none` | Home relay URL or `none` |
| `relay.id` | — | — | empty | Pinned relay id, 64 hex digits |
| `relay.pinned_for` | — | — | empty | Relay `host:port` that `relay.id` belongs to |
| `listen.addr` | `--listen` | — | `0.0.0.0:7441` | UDP listen address |
| `name` | — | — | the host name | Worker name. `lattice add-deck --name` overrides it for one pairing |

```toml
name = "build-01"

[relay]
addr = "udp://relay.example.com:7400"
id = "b41d…09ae"                       # 64 hex digits, written by the pin
pinned_for = "relay.example.com:7400"

[listen]
addr = "0.0.0.0:7441"
```

TBD: a relay-mode node carries no direct path until ROADMAP M2.5. So a worker with a relay is reachable only through it, and a change between `none` and a relay (rule 35) logs `config.restart_needed`. Apply that change live once direct paths land?
An unpinned relay URL registers and pins on first contact (rule 39). A relay that sends no id stops registration with `relay.no_id` (02-connectivity.md, rule 24); there is no direct fallback. `latticed` keeps running, unreachable through that relay, until the user pins or changes the relay.
TBD: on `relay.no_id` or `relay.id_changed`, should `latticed` keep running unreachable (current code), or fail the start?
TBD: a relay host that does not resolve at start fails the start. Retry instead, for a boot before the network is up?
TBD: `latticed` polls the file every 1 s for rule 35. Which reload latency does the spec want?
TBD: a failed read or write of `config.toml` reports `config.io`. Which code?
TBD: the rule for a `name` value? The code refuses an empty name and control characters.

On a deck the worker keys show as `lattice.worker.<key>` (`lattice.worker.relay.addr`), read-only (rule 14).

### CLI

41. `lattice config list` prints every key with its resolved value and source. When `<data dir>/worker/latticed.sock` answers, the CLI sends `ConfigList` (11-control-socket.md › Messages), and the values and sources (`flag`, `env`, `file`, `default`) come from the running daemon. Otherwise the CLI shows only `env`, `file`, and `default` as it sees them, and prints `latticed not running: flags not shown`.
42. `lattice config get <key>` prints the resolved value. It sends `ConfigGet{key}` when the socket answers, else follows the fallback of rule 41.
43. `lattice config set <key> <value>` sends `ConfigSet{key, value}` when the daemon answers, else validates and writes the file itself (rule 34). `set relay.addr` to another relay `host:port`, or between a relay and `none`, prints: `relay changed: paired decks must pair again (lattice add-deck)`. v1 has no address update (01-pairing.md, rule 22). A change of the id alone (`udp://<id>@` on the same `host:port`) is a re-pin and prints nothing: no contact changed.
44. `lattice config reset <key>` removes the key from the file (`ConfigReset{key}` when the daemon answers); the default applies (proposed). `reset relay.id` also removes `relay.pinned_for`; the next contact pins again.
45. `lattice config edit` opens a copy in `$EDITOR` and records the file's blake3 hash. With the daemon running it sends `ConfigReplace{toml, base_hash}`; `latticed` replaces the file only when the copy validates and the file still has `base_hash`. Without a daemon the CLI does the same check on disk. A changed file fails with `config.conflict`; an invalid copy prints its error. Either way the old file stays.
46. An unknown key fails with `config.unknown_key`. An invalid value fails with `config.invalid_value`. A file that is not TOML fails with `config.parse`. The file stays unchanged, and the command exits 1.
   - A failure prints one line on stderr: `error: <code>: <detail>`. The detail names the key, and for an invalid value the form it expects (table below). The code stays first and unchanged.
   - The daemon's `Failed{code}` holds only the code (11-control-socket.md › Messages). The CLI finds the detail itself, in the daemon's order: the key it sent, then the file on disk (for `set` and `reset`), then the value or the text it sent. When none fails with that code, it prints the code alone.
   - An error in the file on disk names its path, with or without a daemon: suffix `(in <path>)`, or `config.parse: <path>: not UTF-8`.

| Failure | Output |
|---|---|
| `lattice config set foo.bar 1` | `error: config.unknown_key: foo.bar` |
| `lattice config set relay.addr nope` | `error: config.invalid_value: relay.addr: expected none or udp://[<relay id>@]<host>:<port>, host in lower case` |
| `lattice config set relay.id abc` | `error: config.invalid_value: relay.id: expected 64 hex digits` |
| `lattice config set relay.pinned_for x` | `error: config.invalid_value: relay.pinned_for: expected <host>:<port>, host in lower case` |
| `lattice config set listen.addr nope` | `error: config.invalid_value: listen.addr: expected <ip>:<port>` |
| `lattice config set name " "` | `error: config.invalid_value: name: expected a non-blank name without control characters` |
| `lattice config set name w1`, file holds a bad `listen.addr` | `error: config.invalid_value: listen.addr: expected <ip>:<port> (in <path>)` |
| `lattice config set foo.bar 1`, file holds an unknown key | `error: config.unknown_key: foo.bar` (the request key is checked first) |
| `lattice config get name`, file not UTF-8 | `error: config.parse: <path>: not UTF-8` |
| `lattice config edit`, the file changed meanwhile | `error: config.conflict: the file changed since it was read; the old file stays` |
| `lattice config edit`, copy not TOML | `error: config.parse: <TOML message>; the old file stays` |

### Install

47. `install.sh worker` (and `all`) asks for the relay through `/dev/tty`, because stdin is the `curl` pipe:

```
Relay for this worker:
  [1] none (direct only, default)
  [2] self-hosted: udp://host:port
```

48. Enter accepts the default.
49. `--relay <url|none>` or `LATTICE_RELAY` answers without asking. With no tty and no answer, the default applies.
50. An invalid URL asks again on a tty, and fails with `config.invalid_value` otherwise.
51. `install.sh` creates the data dir, resolving it as `latticed` does. Then it records the answer by running `lattice config set relay.addr <answer>`, `none` included. That command takes the lock or uses the daemon (rule 34).
52. `install.sh` never changes an existing `config.toml`: with the file present it skips rule 51's `set`. It prints the current `relay.addr` instead. With `--relay` or `LATTICE_RELAY` it also prints a warning that the file was left unchanged.
53. `--dry-run` prints the relay it would write and asks nothing (proposed).

#### Channels and versions

Per-binary releases and the rolling channels: D62.

53a. `--version stable|dev` (or `LATTICE_VERSION`) picks the release channel; the default is `stable`. `latest` means `stable`. Any other value fails: `invalid --version '<value>' (use stable or dev)`.
53b. With no `stable` release yet, the installer uses `dev` and prints `no stable release yet, using the rolling dev build`. Only an HTTP 404 for `stable`'s `versions.txt` means that. Any other failure stops the install with the error of `curl` or `wget`.
53c. The installer reads the channel's `versions.txt`: one line `<package> <build version>` per binary. A binary missing from it fails the install. All binaries come from that one channel.
53d. Per binary of the chosen components, the installer compares that build version with the second field of the installed `<bin dir>/<binary> --version`. Equal: it prints `<binary> <build version> is current` and downloads nothing. Otherwise, a missing or failing binary included, it downloads that binary's asset, checks its sha256, and replaces it. The `--version` probe gets 3 s; a timeout or empty output counts as another version. An old `latticed-proc` without `--version` would serve instead of answering.
53e. The installer replaces nothing until every needed line is found and every needed asset is downloaded and checked. A failure before that leaves every installed binary as it was.
53f. The deck has no `--version`: `install.sh deck` always downloads and replaces `Lattice.app`.
53g. `--dry-run` uses no network, so it cannot read `versions.txt`. Per binary it prints the installed build version (`none` when missing) and the asset URL, fetched only when the channel lists another version. Each conditional service step prints under a `# if <condition>:` line, such as `# if latticed or latticed-proc changed, or latticed-proc upgraded:`.

| Binary | Package | Asset (`<target>`: the machine's Rust target) |
|---|---|---|
| `latticed` | `latticed` | `latticed-<target>.tar.gz` |
| `latticed-proc` | `latticed-proc` | `latticed-proc-<target>.tar.gz` |
| `lattice` | `lattice` | `lattice-<target>.tar.gz` |
| `lattice-relay` | `lattice-relay` | `lattice-relay-<target>.tar.gz` |
| `Lattice.app` | `lattice-deck` | `lattice-deck-aarch64-apple-darwin.zip` |

Each asset has a `<asset>.sha256` beside it.

53h. `stable` lists a binary in `versions.txt` only once all its assets are there. While a newer release replaces them, an asset and its `.sha256` may briefly not match. The install then fails with `checksum mismatch`, and a rerun succeeds.

TBD: pin one binary to a version (`--pin <package>=<version>`)?

#### User services

Planned (M2.11). Pairing and serving need a running `latticed` (D53), so the installer starts both daemons.

54. `install.sh worker` (and `all`) installs `latticed-proc` and `latticed` as user services and starts them: `systemctl --user` units on Linux, LaunchAgents on macOS.
55. `latticed-proc` starts before `latticed` (04-worker.md, `latticed` start order). Each restarts on failure with backoff, and stops after 5 failures in 60 s (proposed).
56. `--no-service` skips rules 54–55. The installer then prints how to start both daemons by hand.
57. Re-install replaces only the binaries whose build version changed (rule 53d). It keeps a replaced `latticed-proc` as `latticed-proc.prev`. Whenever `latticed-proc` runs, the installer runs `latticed-proc upgrade`. A daemon of another build version upgrades in place: same pid, no process dies (D11, D60; [14-proc-state.md](../architecture/14-proc-state.md) rules 11–19). An equal one is left alone, so a rerun retries a failed upgrade. A running daemon that predates in-place upgrades keeps running; the installer prints that a restart, which ends sessions, starts the new binary. `latticed` restarts when it or `latticed-proc` was replaced, or `latticed-proc` upgraded in place; otherwise it is only started when it is not running (proposed).
58. A missing service manager (no user systemd, for example in a container) prints a warning and continues as `--no-service`.

TBD: unit and agent names, file locations, log locations, and whether user services start at boot without a login (`loginctl enable-linger`)?

TBD: offer the public relay as a choice once its host exists?
TBD: should `install.sh all`, which also installs `lattice-relay`, offer this machine's relay as a choice?

## Data

### Schema fields

| Field | Required | Meaning |
|---|---|---|
| `type` | yes | One of Types below |
| `default` | yes | Value of the `default` scope. Must validate |
| `scope` | yes | `user`, `device`, or `worker` (platform only) |
| `title` | yes | Row title |
| `description` | yes | Row description, one or two sentences |
| `min`, `max` | for `int` | Inclusive bounds |
| `values` | for `enum` | Allowed strings |
| `pattern` | for `string`, optional | Regular expression the whole value must match. TBD: regex dialect? |
| `optional` | no, default `false` | `true`: the value may be empty, meaning auto (Types) |

### Types

| Type | Control (desktop) | Control (mobile) | Error |
|---|---|---|---|
| `bool` | Toggle | Toggle | — |
| `int{min,max}` | Number stepper | Number field | `settings.out_of_range` |
| `enum` | Dropdown | Picker row | `settings.not_allowed` |
| `string{pattern}` | Text field | Text field | `settings.pattern_mismatch` |
| `path` | Mono field + browse on the worker | Mono field | `settings.invalid_path` |
| `list<string>` | Editable chips | Editable list | `settings.invalid` |
| `map<string,string>` | Read-only key/value list (v1) | Read-only list | `settings.invalid` |

Modifier `optional`: any type may be optional. Empty means auto: the platform picks the value at run time (`advertise_ip`, `listen_port`). An optional field shows a placeholder (`auto`).

Error codes are proposed. Other codes: `settings.unknown_key`, `settings.invalid` (wrong type).

## Invariants

Checks per [.rules/verification.md](../../.rules/verification.md). Implemented in `lattice-control` (M2.11), `lattice-deck-core` (M2.13), and `lattice` (6).

1. A pin for another relay `host:port` is ignored (rules 29 and 37). Check: tests `a_pin_for_another_host_is_ignored`, `a_deck_pin_applies_only_to_its_relay`.
2. An explicit id in the relay URL is never overwritten by a first-contact pin (rule 38). Check: test `an_explicit_id_is_never_overwritten`.
3. Writes to `config.toml` are serialized: only the `flock` holder writes, and inside `latticed` its one owner runs them in queue order (rule 34). No request waits forever once that owner ended. Check: type (`ConfigStore` takes `&mut self`; clippy `disallowed_types`), tests `config_writes_are_serialized`, `concurrent_writes_stay_serialized_and_in_order`, `calls_fail_and_never_hang_once_the_owner_ends`, `the_owner_end_is_seen_after_a_panic_or_the_last_handle`.
4. A deck pin write keeps every other key of `deck/settings.toml`, and never overwrites an existing entry or a file it cannot parse (rules 29b, 31). Check: test `a_deck_pin_write_keeps_the_other_keys`.
5. A deck pin removal removes only the entry of its `host:port`, keeps every other key and entry, and never touches a file it cannot parse (rules 29b, 31a). Check: test `a_deck_pin_removal_keeps_the_other_keys`.
6. A refused `lattice config` command prints one line that starts with its stable code and names the key, with or without a daemon, and exits 1 (rule 46). Check: tests `errors_name_the_key_and_the_expected_form`, `without_a_daemon_the_cli_writes_the_file_under_the_lock`, `with_a_daemon_the_cli_goes_through_the_socket`.
7. An editor write of `relay` or `direct` keeps every other key and table of `deck/settings.toml`, and never touches a file it cannot parse (rules 29b, 29c; proposed). Check: tests `an_editor_write_keeps_the_other_keys`, `a_key_in_another_form_is_never_rewritten`.

## UI

Design system: patterns.md › Settings; components.md › Settings row, Relay RTT level, Status notice, Test relay result, Read-only notice.
Canvas: "Settings registry", "Settings tab", "Settings · Connectivity", "Settings · Connectivity · states", "Settings · worker", "Raw settings.toml", "Mobile — Settings", "Mobile — Settings · Connectivity", "Mobile — Settings › Connectivity · states".

## Open questions

- TBD: worker settings writable from the deck (after v1)?
