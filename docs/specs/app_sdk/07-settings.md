# Settings
Status: draft
Owns: the app-facing contract for declaring settings, canonical setting records, and receiving resolved values, including scopes, control types, delivery, and error codes.
Abstract: apps declare typed settings in their manifest and read only resolved values in their own namespace. Resolution precedence is device, user, then schema default, and invalid stored values are retained but never applied. Viewers receive resolved snapshots through a narrow host call and change export; runners cannot read deck-local settings. Product editing and screen behavior belong to product UI.

```mermaid
flowchart TB
    decl["app.toml [settings.font_size]"] --> key["key: &lt;app id&gt;.font_size"]
    key --> prec["device override → user value → schema default"]
    prec --> snap["SettingsSnapshot bytes"]
    snap --> viewer["granted viewer render cache"]
```

- ST-1. Every applied setting has a schema.
- ST-2. App settings use the app id as namespace.
- ST-3. Apps never read platform or other app namespaces.
- ST-4. Resolution precedence is device, user, then schema default.
- ST-5. Worker-scope settings are platform-only.
- ST-6. Settings are configuration input, not synchronized app state.

## Manifest declaration
```toml
[settings.font_size]
type = "int"
min = 8
max = 32
default = 13
scope = "user"
title = "Font size"
description = "Terminal font size in points."
```
- ST-7. `[settings.<name>]` registers `<app id>.<name>`.
- ST-8. A name segment matches `[a-z][a-z0-9_]*`.
- ST-9. Required fields are `type`, `default`, `scope`, `title`, and `description`.
- ST-10. Optional schema fields are `min`, `max`, `values`, `pattern`, and `optional`.
- ST-27. In v1 a setting name is exactly one segment matching ST-8, so a dot or multiple segments is invalid.
- ST-28. A setting encodes as canonical `SettingDecl` `{ name: string, type: SettingType, default: SettingValue, scope: SettingScope, title: string, description: string, min: option<i64>, max: option<i64>, values: list<string>, pattern: option<string>, optional: bool }`, with absent optional TOML fields encoded as none, empty list, and false.
- ST-29. `SettingType` encodes `0 = bool`, `1 = int`, `2 = enum`, `3 = string`, `4 = path`, `5 = list_string`, `6 = map_string_string`; `SettingScope` encodes `0 = device`, `1 = user`, `2 = worker`; `SettingValue` encodes `0 = bool(bool)`, `1 = int(i64)`, `2 = text(string)`, `3 = list(list<string>)`, `4 = map(map<string,string>)`, `5 = unset`.
- ST-30. All records and enums of ST-28 and ST-29 encode as canonical postcard per RPC-35 of [../core/03-rpc.md](../core/03-rpc.md) with append-only variant indexes.
- ST-31. `name` fits `MAX_SETTING_NAME_BYTES`, `title` and `description` fit `MAX_SETTING_TEXT_BYTES`, and `values` holds at most `MAX_SETTING_VALUES` entries.
- ST-32. A `SettingDecl` validates only when its type and features match: `int` alone uses inclusive `min`/`max` with `min <= max`; `enum` uses a nonempty `values` list; `string` may use `pattern`; `unset` is valid only with `optional = true`.
- ST-33. A `SettingDecl` with `scope = worker` is invalid per ST-25, and a schema failing ST-32, ST-25, or the default check of ST-12 invalidates its manifest per [12-package-manifest.md](12-package-manifest.md).
- ST-43. `pattern` uses the Lattice whole-value pattern dialect: the pattern matches the entire value, optional `^` at its start and `$` at its end are accepted, and the supported syntax is literal characters, `.` for any scalar value, `\d` for ASCII digits, `\w` for ASCII letters, digits, and `_`, `\s` for whitespace, backslash escapes for `\\ \. \* \+ \? \( \) \[ \] \| \^ \$ \-`, character classes `[...]` with ranges and leading negation, grouping `(...)`, alternation `|`, and greedy quantifiers `*`, `+`, and `?`; lookaround, backreferences, lazy quantifiers, brace quantifiers, and anchors elsewhere are unsupported, and an invalid `pattern` invalidates the setting schema.
- ST-44. A `pattern` is at most `MAX_PATTERN_BYTES` UTF-8 bytes and nests parentheses at most `MAX_PATTERN_DEPTH` deep; a longer or deeper pattern is invalid.

## Types
| Type | Meaning | Validation error |
|---|---|---|
| `bool` | Boolean | — |
| `int` | Integer with optional inclusive bounds | `settings.out_of_range` |
| `enum` | One string from `values` | `settings.not_allowed` |
| `string` | String with optional whole-value pattern | `settings.pattern_mismatch` |
| `path` | Path value | `settings.invalid_path` |
| `list<string>` | String list | `settings.invalid` |
| `map<string,string>` | String map | `settings.invalid` |
- ST-11. `optional = true` allows an empty `unset` value meaning automatic selection.
- ST-12. The schema default must itself validate.
- ST-34. Stored values validate against their schema; `enum` values are text values from the list, and `path`, `list<string>`, and `map<string,string>` use text, list, and map values respectively.

## Scopes
| Scope | Meaning | App may declare |
|---|---|---|
| `device` | Local to one deck | Yes |
| `user` | Shared by the user's decks | Yes |
| `default` | Schema fallback | Implicit in every schema |
| `worker` | Resolved on one worker | Platform-only |
- ST-13. Device overrides user.
- ST-14. User overrides default.
- ST-15. A value equal to the next lower scope removes the override.
- ST-16. Invalid stored values are retained but not applied.
- ST-45. A retained value leaves the store only when the user changes or resets that setting.
- ST-17. Resolution falls through to the next valid lower scope.
- ST-35. The deck stores overrides in its own data dir at device precedence, also for settings of scope `user`.
- ST-36. No shared user-settings document exists, so a future shared setting enters the app's typed-delta state tree per ST-21.
- ST-46. A stored override is never sent to a worker.
- ST-47. The deck resolves a viewer's snapshot against the settings declared by the package of that viewer.
- ST-48. The deck delivers a changed snapshot to a live viewer without recreating it.

## Read delivery
| Question | Contract |
|---|---|
| What can a viewer read? | Resolved snapshot of only its app's declared settings |
| Are values typed? | Yes, as canonical `SettingValue` variants |
| How are values delivered? | `settings-snapshot` host import plus `settings-changed` export |
| When are changes sent? | When resolved snapshot canonical bytes change |
| Can an app write settings? | No app write API exists |
- ST-37. `SettingsSnapshot` is record `{ entries: list<SettingEntry> }` and `SettingEntry` is record `{ name: string, value: SettingValue }`, sorted byte-wise by `name`, with exactly one entry per declared setting and resolved valid value; its canonical encoding fits `MAX_SETTINGS_SNAPSHOT_BYTES`.
- ST-38. A granted 1.1.0 viewer imports `settings-snapshot: func() -> list<u8>` returning its own canonical `SettingsSnapshot`; no key argument or cross-app query exists.
- ST-39. The host invokes viewer export `settings-changed` once after a successful `load`, before the first `render`, and whenever snapshot canonical bytes change; inside it the viewer fetches and caches the snapshot.
- ST-40. `render` is pure and reads only the viewer's cached settings; a `settings-changed` or snapshot failure follows WR-49 of [15-wasm-runtime.md](15-wasm-runtime.md).
- ST-41. A stored invalid write produces no snapshot change and no notification per ST-23; equal canonical snapshots never produce a notification.
- ST-18. A viewer runs on the deck that owns device settings.
- ST-19. A runner runs on the worker, which does not own the user settings document.
- ST-20. Apps must not assume that a runner can read deck-local settings.
- ST-21. A setting that affects shared behavior enters the app's typed-delta state tree per [../core/04-sync-protocol.md](../core/04-sync-protocol.md).
- ST-42. The runner world imports no settings interface, a 1.0.0 viewer cannot import settings, and any ungranted settings import fails instantiation per WR-19 and WA-22 of [15-wasm-runtime.md](15-wasm-runtime.md).
- ST-22. Notifications occur when the resolved value changes.
- ST-23. An invalid write produces no applied value change.

## Worker configuration
- ST-24. Worker settings are platform-owned values resolved on the worker.
- ST-25. Apps cannot declare worker-scope keys.
- ST-26. Apps cannot write worker configuration.

| Constant | Meaning | Value |
|---|---|---|
| `MAX_SETTING_NAME_BYTES` | largest setting name | code const |
| `MAX_SETTING_TEXT_BYTES` | largest title or description | code const |
| `MAX_SETTING_VALUES` | largest enum values list | code const |
| `MAX_SETTINGS_SNAPSHOT_BYTES` | largest canonical `SettingsSnapshot` | code const |
| `MAX_PATTERN_BYTES` | largest setting pattern in UTF-8 bytes | code const |
| `MAX_PATTERN_DEPTH` | deepest setting pattern parenthesis nesting | code const |

## Open questions
- TBD: Which path forms are valid for worker-local and device-local settings?
- TBD: Can settings schemas change in package upgrades without migration?
- TBD: How are removed settings reported to an app?
- TBD: Will shared user-scope settings ever sync to workers, and through which state schema?
