# Package manifest 1.4.0 timer and tick

Status: draft
Owns: 1.4.0 manifest `timer` capability syntax, `[runner].tick_interval_ms`, canonical layout updates, and validation rules.

Abstract: this child of [12-package-manifest.md](12-package-manifest.md) extends [12-package-manifest-1-3.md](12-package-manifest-1-3.md) for `api = "lattice:app@1.4.0"`. The 1.0.0 through 1.3.0 canonical manifest layouts stay frozen. Timer runtime semantics live in [04-timer.md](04-timer.md).

## TOML syntax 1.4.0

```toml
api = "lattice:app@1.4.0"

[runner]
# optional; periodic host tick interval in milliseconds (minimum 100)
tick_interval_ms = 5000

[[capabilities]]
name = "timer"
min_interval_ms = 1000
max_active = 4
```

- MF-59: A 1.4.0 manifest accepts `api = "lattice:app@1.4.0"` and inherits the 1.3.0 `fs` and `net` structured resource rules.
- MF-60: A 1.4.0 capability name is only `fs`, `net`, or `timer`.
- MF-61: A `timer` capability entry accepts optional `min_interval_ms` and `max_active` integer fields and no `resources` field.
- MF-62: Omitting `min_interval_ms` defaults to `TIMER_MIN_INTERVAL_FLOOR_MS` (`100` ms), and a value below `100` is invalid.
- MF-63: Omitting `max_active` defaults to `TIMER_DEFAULT_MAX_ACTIVE` (`16`), and a value of `0` is invalid.
- MF-64: A `timer` capability entry with unknown keys or a `resources` list invalidates the package fail-closed.
- MF-65: `[runner]` accepts an optional `tick_interval_ms` integer field on 1.4.0 manifests for host-driven `tick` invocations.
- MF-66: Setting `tick_interval_ms` on a non-1.4.0 manifest fails validation fail-closed.
- MF-67: Setting `tick_interval_ms` below `100` ms or below the declared `min_interval_ms` fails validation fail-closed.
- MF-68: When `tick_interval_ms` is absent, the host never invokes the `tick` export on that package.

## Canonical layout 1.4.0

- MF-69: The 1.0.0 through 1.3.0 canonical manifest layouts stay byte-for-byte and identifier-for-identifier frozen.
- MF-70: The package decoder selects the 1.4.0 layout when `api` equals `"lattice:app@1.4.0"` and rejects non-canonical bytes before validation.
- MF-71: Capability records in a 1.4.0 canonical manifest remain sorted by unique capability name.
- MF-72: A `timer` capability record encodes `{name, min_interval_ms, max_active}` with resolved defaults when omitted in TOML.
- MF-73: `[runner]` encodes optional `tick_interval_ms` as `option<u64>` after the existing 1.3.0 runner fields.

## Validation

| Failure | Build error | Package error |
|---|---|---|
| `timer` declared in a non-1.4.0 manifest | `invalid_field` | `package.invalid_capability` |
| `tick_interval_ms` in a non-1.4.0 manifest | `invalid_field` | `package.invalid_manifest` |
| `min_interval_ms < 100` or `tick_interval_ms < 100` | `invalid_field` | `package.invalid_capability` |
| `tick_interval_ms < min_interval_ms` | `invalid_field` | `package.invalid_capability` |
| `max_active == 0` | `invalid_field` | `package.invalid_capability` |
| Unknown key on `timer` capability | `unknown_field` | n/a |

## Open questions
- TBD: should `tick_interval_ms` also be configurable per worker through app settings in a future 1.x version?
