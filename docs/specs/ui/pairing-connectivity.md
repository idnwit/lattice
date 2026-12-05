# 01 — Pairing and connectivity

Status: draft
Owns: worker pairing, connect info, link states, recovery, offline input, and sync states.

## Design

Pairing and connectivity UI make trust, link quality, and recovery visible.

```text
worker: lattice pair
   └─ connect info ─▶ deck Add worker ─▶ paired keys
                           │
                           └─ relay-first → direct upgrade → fallback
```

| Surface | User must see |
|---|---|
| Add worker | Paste/connect input, pairing progress, success or stable error |
| Link state | Connected, connecting, stalled, offline with shape + text |
| Recovery | Last confirmed tree remains visible |
| Offline edit | Refused visibly; nothing silently queues |
| Direct-only | Explicit troubleshooting state |

## Details

### Pairing model

- There is no server account. The worker prints connect info for the user to copy.
- The deck pastes connect info into the Add worker flow.
- Pairing is one-time. Later connects use the saved worker contact.
- The deck does not create, copy, or manage a pairing code.

### Add worker — desktop

`+` on the worker rail opens the Add worker popup.

| Part | Behavior |
|---|---|
| Header | `Add worker` and close control |
| Lead | Paste the connect info from `lattice pair` on the worker: |
| Field | Paste field for connect info |
| Action | `Add` parses and dials |

- Close and `Escape` hide the popup. An in-flight `Add` continues.
- `Add` on an already paired worker replaces that worker's line.
- Success links to the worker and makes it active.
- With no paired worker, the workspace offers `No worker yet.` and `Add worker`.

### Add worker — mobile

Mobile opens a bottom sheet from the sessions drawer.

- The sheet uses `r/12` and a 16px gutter.
- It has a header, close control, lead text, paste field, and full-width `Add`.
- The status line follows the pairing-state table below.

TBD: sheet vs full screen, success copy, and copy-action confirmation.

### Pairing states

| State | UI | Exit |
|---|---|---|
| `Idle` | Paste field and `Add` | `Add` starts dialing |
| `Dialing` | `pairing with worker…` | `PairOk` or error |
| `Paired` | `paired · <worker name>` | Terminal state |
| `Ended` | Error code, paste field, `Add` | `Add` starts again |

Pairing accepts surrounding spaces and ignores case. Malformed input fails with `pair.invalid_code`.

### Pairing errors

| Code | User-facing meaning |
|---|---|
| `pair.invalid_code` | Not valid connect info. Copy it again from `lattice pair`. |
| `pair.denied` | Worker refused it. Run `lattice pair` again. |
| `pair.timeout` | No `PairOk` arrived within the timeout. |

Other transport and relay codes pass through unchanged.

### After pairing

- The worker rail shows the worker monogram and link state.
- The worker contact is the only published address.
- A worker relay change changes its contact. The deck must pair again.
- Removing a deck from the worker revokes access. Open connections close.

TBD: worker rename flow. TBD: recovery flow when every deck is lost.

### Worker install — relay prompt

`install.sh worker` asks for the worker relay on the terminal.

```text
Relay for this worker:
  [1] none (direct only, default)
  [2] self-hosted: udp://host:port
```

- Enter accepts the default.
- `--relay <url|none>` or `LATTICE_RELAY` answers without asking.
- With no tty and no answer, the default applies.
- An invalid URL asks again on a tty. Otherwise it fails with `config.invalid_value`.
- `--dry-run` prints the relay it would write and asks nothing.
- With an existing `config.toml`, install leaves it unchanged and prints the current value.

TBD: public relay host. TBD: supported install URL and OS/arch list.

### Link states

Every connection starts through a relay when available. It can upgrade to direct in the background.
A path change does not restart sessions or panes.

| State | Meaning | Status-bar copy |
|---|---|---|
| `connecting` | Dialing or waiting before retry | `build-01 · connecting` |
| `up` | Link is usable | `build-01 · direct · 3ms` or `build-01 · relay · 64ms` |
| `stalled` | Connection lives but no path answered | `build-01 · stalled · relay` |
| `lost` | Connection ended; deck is reconnecting | `build-01 · reconnecting · <error code>` |
| `no worker` | No paired worker | `no worker` |

- A relay path shows `· via <relay host>`.
- A stalled link shows no RTT.
- Reconnect waits start at 500ms, double to 8s, and reset after a successful link.
- Panes and viewers stay open during reconnects.
- Input sent while `lost` fails. Actions sent while `lost` return `deck.offline`.

TBD: does a stalled worker accept tree actions, or refuse them with `deck.offline`?

### Worker status

Rail entries use three status meanings.

| Status | Link states | Meaning |
|---|---|---|
| connected | `up` | Direct or relay path is alive |
| connecting | `connecting`, `stalled` | Link is not yet healthy |
| offline | `lost`, `refused` | Worker is unreachable or refused |

Each status has a distinct shape and text. Hue alone never carries it.

An asleep worker keeps its last tree. The panel shows:

```text
Asleep. Sessions restore when it wakes.
```

It also offers `Wake`.

TBD: exact selected-worker status wording. TBD: wake mechanism.

### Input-loss notices

One notice appears inside the pane, above its input. It never enters terminal output.

| When | Text | Action |
|---|---|---|
| Input sent while `stalled` | `stalled · <n> inputs in flight · arrives in order when the link recovers` | None |
| `stalled` becomes `lost` | `link lost · <n> inputs not delivered · not resent` | `Dismiss` |
| Input refused while offline | `deck.offline · <n> inputs not delivered · not resent` | `Dismiss` |

- The notice lists the last three inputs in mono, joined by ` · `.
- More than three adds ` · …`. An empty submit shows `(empty line)`.
- A key shows its chord, such as `ctrl+c` or `enter`.
- The deck never resends lost input.
- The not-delivered list stays across reconnect until `Dismiss`.
- A closed instance loses both lists.

TBD: should terminal keystrokes group as one input per line? TBD: exact key and press labels.

### Direct-only troubleshooting

With relay `none`, pairing needs the deck to reach the worker address directly.
Behind NAT it can fail with `pair.timeout`.

Workarounds:

- Use the same LAN.
- Use a VPN route without masquerade.
- Use an overlay such as ZeroTier.
- Give the worker a relay. The deck still needs no relay.

### Sync states

Device sync covers device list, worker list, port-forward config, app settings, and app/layout definitions.

| State | Text |
|---|---|
| synced | `sync · up to date` plus worker/session/agent counts |
| syncing | `sync · syncing` plus what is being pushed |
| offline | `sync · offline` |

TBD: whether the optional ciphertext store is enabled by default.
TBD: relay regions and selection.
