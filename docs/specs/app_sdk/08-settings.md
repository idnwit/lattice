# Settings

Status: draft
Owns: the app-facing contract for declaring settings and receiving resolved values, including scopes, control types, and error codes.

Abstract: apps declare typed settings in their manifest and read only resolved values in their own namespace. Resolution precedence is device, user, then schema default. Product editing and screen behavior stay in `docs/specs/ui/settings.md`.

```mermaid
flowchart TB
    decl["app.toml [settings.font_size]"] --> key["key: &lt;app id&gt;.font_size"]
    key --> prec["device override → user value → schema default"]
    prec --> out["resolved value + change notification"]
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
- ST-8. A name segment matches `[a-z][a-z0-9_]*`, proposed.
- ST-9. Required fields are `type`, `default`, `scope`, `title`, and `description`.
- ST-10. Optional schema fields are `min`, `max`, `values`, `pattern`, and `optional`.
- TBD: Can a setting name contain multiple segments?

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

- ST-11. `optional = true` allows an empty value meaning automatic selection.
- ST-12. The schema default must itself validate.
- TBD: Which regex dialect validates `pattern`?
- TBD: Which path forms are valid for worker-local and device-local settings?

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
- ST-17. Resolution falls through to the next valid lower scope.

## Read contract

| Question | Current contract |
|---|---|
| What can an app read? | Only resolved values in its own namespace |
| Are values typed? | Yes, according to their schemas |
| Are changes pushed? | Yes, as resolved-value change notifications |
| Can an app write settings? | No app write API is defined |
| Is exact access syntax stable? | Unresolved |

- TBD: What host call exposes settings to viewers and runners?

## Runner and viewer boundary

- ST-18. A viewer runs on the deck that owns device settings.
- ST-19. A runner runs on the worker, which does not own the user settings document.
- ST-20. Apps must not assume that a runner can read deck-local settings.
- ST-21. A setting that affects shared behavior enters the app's typed-delta state tree per [../core/04-sync-protocol.md](../core/04-sync-protocol.md).
- TBD: How do user settings reach workers?
- TBD: Can viewers read settings directly while runners cannot?

## Change notification

- ST-22. Notifications occur when the resolved value changes.
- ST-23. An invalid write produces no applied value change.
- TBD: What host interface delivers change notifications?

## Relationship to worker configuration

- ST-24. Worker settings are platform-owned values resolved on the worker.
- ST-25. Apps cannot declare worker-scope keys.
- ST-26. Apps cannot write worker configuration.
- TBD: Does any app-facing worker configuration exist in v1?

## Open questions

- TBD: How are user-scope values delivered to workers when runners need them?
- TBD: Can settings schemas change in package upgrades without migration?
- TBD: How are removed settings reported to an app?
