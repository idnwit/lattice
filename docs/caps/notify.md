# Capability: notify

Status: draft
Owns: deck notifications, as seen by apps. Replaces the permission `notify`.
Id: `dev.lattice.deck.notify`, version 1. Sides: viewer (deck only). Decision: D63.

## Methods

| Method | Effect on this deck |
|---|---|
| `post(title, body)` | Show a system notification on this deck |

1. A viewer runs only on decks that view its instance. TBD: how does a runner event (an agent waiting for approval) notify decks that do not view it?
2. TBD: title and body length limits, and rate limits?

## Needs

None.

## Permission

```toml
[caps."dev.lattice.deck.notify"]
version = 1
```

## Invariants

1. A post without the grant shows nothing. Check: test `no_notification_without_grant`.
