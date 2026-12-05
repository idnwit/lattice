# 05 — Settings

Status: draft
Owns: settings editor, scopes, controls, validation copy, worker config display, and settings CLI copy.

Canonical chords live in [keyboard.md](keyboard.md).

## Design

Settings UI edits typed configuration by scope; apps never own this screen.

```text
schema default
   ↑ user sync
   ↑ device override
resolved value → editor row
```

| Principle | Contract |
|---|---|
| Typed rows | Every row shows type, scope, validation, and source |
| Scope-aware | Device/user/default/worker behavior stays distinct |
| Worker config | Worker values resolve on the target worker |
| TOML view | Advanced view remains inspectable and explicit |
| Mobile | Same settings model in sheet/row form |

## Details

### Entry points

- The settings chord opens or focuses the Settings tab.
- The command palette can open Settings.
- The gear button sits at the bottom of the worker rail.
- A second open focuses the existing Settings tab.

The gear never uses accent for its active state.

### Desktop editor

The Settings tab has:

- Search field.
- Scope picker: `User` or `This deck`.
- `{}` TOML-view button.
- Tree with Appearance, Keyboard, Connectivity, Workers, and Apps.
- Content pane with setting rows.

The scope picker chooses where edits write.
Search matches key id, title, and description. `@modified` keeps modified rows.

The selected tree node has a muted left bar. The bar turns accent only while the tree has keyboard focus.
Worker nodes show their link glyph. App nodes show an error count for invalid values.

### Mobile editor

- Settings opens as grouped section cards.
- Each section drills into a page.
- Rows are at least 44px.
- There is no TOML view.

TBD: exact mobile entry point.

### Scopes

| Scope | Meaning |
|---|---|
| User | Synced user settings |
| This deck | Device-local override |
| Worker | Stored on the worker, read-only on deck |
| default | Schema default |

Until user sync exists, the note reads `Not synced yet`.
The device scope can read `Overrides User on this deck only`.

Resolution uses the first valid value from device to user to default.
A write equal to the next scope removes the key from that scope.

### Setting rows

Each row shows title, key id, description, and control.

Controls by type:

| Type | Desktop control | Mobile control |
|---|---|---|
| `bool` | Toggle | Toggle |
| `int` | Number stepper | Number field |
| `enum` | Dropdown | Picker row |
| `string` | Text field | Text field |
| `path` | Mono field plus worker browse | Mono field |
| `list<string>` | Editable chips | Editable list |
| `map<string,string>` | Read-only list | Read-only list |

An optional field shows placeholder `auto`.

Validation errors use stable codes:

- `settings.out_of_range`
- `settings.not_allowed`
- `settings.pattern_mismatch`
- `settings.invalid_path`
- `settings.invalid`
- `settings.unknown_key`

### Row states

- Modified rows show `modified · default <value>` and reset `↺`.
- Reset removes the key from the selected scope.
- Invalid input is not stored. The row shows the error code and message.
- The previous value stays in effect after invalid input.
- A stored invalid value falls through to the next scope and flags the row.
- Worker rows are read-only.

Read-only worker rows show a command such as:

```text
❯ lattice config set <key> <value>
```

They also show source meta such as `from <path> · read 12s ago`.

### Connectivity settings

Current deck settings:

| Key | Scope | Meaning |
|---|---|---|
| `lattice.connectivity.direct` | User, device override | Upgrade links to direct paths |
| `lattice.connectivity.advertise_ip` | Device | IP offered for direct path |
| `lattice.connectivity.listen_port` | Device | Local UDP port |

- Direct off keeps links on relays and exposes the deck IP to that relay.
- A worker without a relay is unreachable while direct is off.
- Empty advertise IP and listen port mean auto.

The deck has no home-relay setting and no relay status page.

### Worker config

Worker keys appear as `lattice.worker.<key>` and stay read-only.

`lattice config` provides list, get, set, reset, and edit.
Errors print one line beginning with a stable code.

Example:

```text
error: config.invalid_value: relay.addr: expected none or udp://<host>:<port>, host in lower case
```

Changing `relay.addr` prints:

```text
relay changed: paired decks must pair again (lattice pair)
```

Worker install and the relay prompt live in [pairing-connectivity.md](pairing-connectivity.md).

### TOML view

- `{}` opens the selected scope as a new tab.
- The view is read-only in v1.
- It renders stored scope data, not a disk file.
- Mobile has no TOML view.

### Open questions

TBD: whether worker settings become writable from the deck.
TBD: exact `config.io` error code. TBD: worker-name validation rule.
TBD: regex dialect for string-pattern settings.
