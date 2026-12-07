# 05 — Settings

Status: draft
Owns: the settings editor screens, scope editing UX, validation copy presentation, worker config display, and settings CLI copy.

Abstract: the settings editor is the product surface for typed configuration, and apps never own this screen. The capability contract for scopes, control types, resolution, and error codes lives in [../app_sdk/07-settings.md](../app_sdk/07-settings.md). This spec defines what the user sees and does: editor structure, row states, and copy; canonical chords live in [07-keyboard.md](07-keyboard.md).

```mermaid
flowchart BT
    schema["schema default"] --> user["user sync"]
    user --> device["device override"]
    device --> resolved["resolved value"]
    resolved --> row["editor row"]
```

| Principle | Contract |
|---|---|
| Typed rows | Every row shows type, scope, validation, and source |
| Scope-aware | Device, user, default, and worker editing stay visually distinct |
| Worker config | Worker values are read-only on the deck |
| TOML view | Advanced view remains inspectable and explicit |
| Mobile | Same settings model in sheet and row form |

## Entry points

- SE-1. The settings chord, command palette, or worker-rail gear opens or focuses the one Settings tab.
- SE-2. The gear sits at the bottom of the worker rail and never uses accent for its active state.

## Desktop editor

The Settings tab has a search field, a scope picker (`User` or `This deck`), a `{}` TOML-view button, a tree with Appearance, Keyboard, Connectivity, Workers, and Apps, and a content pane with setting rows.

- SE-3. The scope picker chooses where edits write.
- SE-4. Search matches key id, title, and description, and `@modified` keeps modified rows.
- SE-5. The selected tree node has a muted left bar, which turns accent only while the tree has keyboard focus.
- SE-6. Worker nodes show their link glyph.
- SE-7. App nodes show an error count for invalid values.

## Mobile editor

- SE-8. Settings opens as grouped section cards, each drilling into a page.
- SE-9. Rows are at least 44px, and there is no TOML view.

## Scope editing UX

| Scope | What the user sees |
|---|---|
| User | Synced user settings, with the note `Not synced yet` until user sync exists |
| This deck | Device-local override, with the note `Overrides User on this deck only` |
| Worker | Stored on the worker, read-only on deck |

- SE-10. Scope meaning, precedence, and fallthrough follow [../app_sdk/07-settings.md](../app_sdk/07-settings.md).
- SE-11. The editor offers only device and user scopes as write targets.

## Setting rows

- SE-12. Each row shows title, key id, description, and control.
- SE-13. Control types and their validation error codes are defined in [../app_sdk/07-settings.md](../app_sdk/07-settings.md).

The same control types render as:

| Type | Desktop control | Mobile control |
|---|---|---|
| `bool` | Toggle | Toggle |
| `int` | Number stepper | Number field |
| `enum` | Dropdown | Picker row |
| `string` | Text field | Text field |
| `path` | Mono field plus worker browse | Mono field |
| `list<string>` | Editable chips | Editable list |
| `map<string,string>` | Read-only list | Read-only list |

- SE-14. An optional field shows the placeholder `auto`.

## Row states and validation copy

- SE-15. Modified rows show `modified · default <value>` and reset `↺`, which removes the key from the selected scope.
- SE-16. Invalid input is not stored, and the row shows the error code and message inline.
- SE-17. The previous value stays in effect after invalid input.
- SE-18. A stored invalid value flags the row while resolution falls through.
- SE-19. Worker rows are read-only and show a command `❯ lattice config set <key> <value>` plus source meta such as `from <path> · read 12s ago`.

## Connectivity settings

| Key | Scope | Meaning |
|---|---|---|
| `lattice.connectivity.direct` | User, device override | Upgrade links to direct paths |
| `lattice.connectivity.advertise_ip` | Device | IP offered for direct path |
| `lattice.connectivity.listen_port` | Device | Local UDP port |

- SE-20. Empty advertise IP and listen port display as auto.
- SE-21. The deck has no home-relay setting and no relay status page.

The connectivity behavior behind these keys lives in [01-pairing-connectivity.md](01-pairing-connectivity.md).

## Worker config display

- SE-22. Worker keys appear as `lattice.worker.<key>` and stay read-only.
- SE-23. `lattice config` provides list, get, set, reset, and edit.
- SE-24. Errors print one line beginning with a stable code, such as `error: config.invalid_value: relay.addr: expected none or udp://<host>:<port>, host in lower case`.
- SE-25. Changing `relay.addr` prints `relay changed: paired decks must pair again (lattice pair)`.

## TOML view

- SE-26. `{}` opens the selected scope as a new tab.
- SE-27. The view is read-only in v1 and renders stored scope data, not a disk file.

## Open questions

- TBD: what is the exact mobile entry point?
- TBD: do worker settings become writable from the deck?
- TBD: what is the exact `config.io` error code?
- TBD: what is the worker-name validation rule?
