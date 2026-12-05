# Settings

Status: draft
Owns: the app-facing contract for declaring settings and receiving resolved values.
Product editing and screen behavior stay in `docs/specs/ui/settings.md`.

## Design

Apps declare typed settings in their manifest and read only resolved values in their own namespace.

```text
app.toml [settings.font_size]
          │
          ▼
key: <app id>.font_size
          │
device override → user value → schema default
          │
          ▼
resolved value + change notification
```

1. Every applied setting has a schema.
2. App settings use the app id as namespace.
3. Apps never read platform or other app namespaces.
4. Resolution precedence is device, user, then schema default.
5. Worker-scope settings are platform-only.
6. Settings are configuration input, not synchronized app state.
7. The exact runner-facing read API is unresolved.

## Details

### Manifest declaration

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

1. `[settings.<name>]` registers `<app id>.<name>`.
2. A name segment matches `[a-z][a-z0-9_]*`, proposed.
3. Required fields are `type`, `default`, `scope`, `title`, and `description`.
4. Optional schema fields are `min`, `max`, `values`, `pattern`, and `optional`.
5. TBD: Can a setting name contain multiple segments?

### Types

| Type | Meaning | Validation error |
|---|---|---|
| `bool` | Boolean | — |
| `int` | Integer with optional inclusive bounds | `settings.out_of_range` |
| `enum` | One string from `values` | `settings.not_allowed` |
| `string` | String with optional whole-value pattern | `settings.pattern_mismatch` |
| `path` | Path value | `settings.invalid_path` |
| `list<string>` | String list | `settings.invalid` |
| `map<string,string>` | String map | `settings.invalid` |

1. `optional = true` allows an empty value meaning automatic selection.
2. The schema default must itself validate.
3. TBD: Which regex dialect validates `pattern`?
4. TBD: Which path forms are valid for worker-local and device-local settings?

### Scopes visible to apps

| Scope | Meaning | App may declare |
|---|---|---|
| `device` | Local to one deck | Yes |
| `user` | Shared by the user's decks | Yes |
| `default` | Schema fallback | Implicit in every schema |
| `worker` | Resolved on one worker | Platform-only |

1. Device overrides user.
2. User overrides default.
3. A value equal to the next lower scope removes the override.
4. Invalid stored values are retained but not applied.
5. Resolution falls through to the next valid lower scope.

### Read contract

| Question | Current contract |
|---|---|
| What can an app read? | Only resolved values in its own namespace |
| Are values typed? | Yes, according to their schemas |
| Are changes pushed? | Yes, as resolved-value change notifications |
| Can an app write settings? | No app write API is defined |
| Is exact access syntax stable? | Unresolved |

TBD: What host call or environment need exposes settings to viewers and runners?

### Runner and viewer boundary

1. A viewer runs on the deck that owns device settings.
2. A runner runs on the worker, which does not own the user settings document.
3. Therefore runner access to user or device values is unresolved.
4. Apps must not assume that a runner can read deck-local settings.
5. If a setting affects shared behavior, its effective value must enter committed state through a defined path.
6. TBD: How do user settings reach workers?
7. TBD: Can viewers read settings directly while runners cannot?

### Change notification

```text
device write ─┐
user sync ────┼─▶ resolution ─▶ changed? ─▶ app notification
schema update ┘
```

1. Notifications occur when the resolved value changes.
2. An invalid write produces no applied value change.
3. TBD: Is notification part of `Env`, a capability need, or a dedicated input?

### Relationship to worker configuration

1. Worker settings are platform-owned values resolved on the worker.
2. Apps cannot declare worker-scope keys.
3. Apps cannot write worker configuration.
4. If an app depends on worker configuration, a platform capability must expose that specific fact.
5. TBD: Does any app-facing worker configuration exist in v1?

### Appropriate uses

| Appropriate | Inappropriate |
|---|---|
| Font size preference | Per-instance process secrets |
| UI density preference | Shared instance state |
| Default editor behavior | Port allocation |
| App-specific user choice | Data required for deterministic replay |

### Invariants

1. An app cannot read another app's namespace.
2. An app cannot read platform-only `lattice.*` keys unless a platform contract exposes them.
3. Invalid stored values never apply.
4. Settings changes are not replayed process input.
5. Worker-scope declarations by apps are refused.

### Open questions

- TBD: What exact SDK type and call expose resolved settings?
- TBD: Are settings readable by runners, viewers, or both?
- TBD: How are user-scope values delivered to workers when runners need them?
- TBD: Can settings schemas change in package upgrades without migration?
- TBD: How are removed settings reported to an app?
- TBD: Are setting values available during runner `start`, viewer first render, or only after first environment reconciliation?
