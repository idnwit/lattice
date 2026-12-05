# Deck KV

Status: draft
Owns: the viewer-facing device-local key-value capability.
Capability id: `dev.lattice.deck.kv`, version 1. Side: viewer.

## Design

Deck KV stores small app-owned choices on one viewing device.

```text
viewer ── put/delete ─▶ deck KV scope
viewer ◀── prefix entries ── need
```

1. One scope exists per install identity and project on one deck.
2. Data never leaves that deck.
3. Data is not synchronized through the worker or user metadata.
4. Writes are fire-and-forget device effects.
5. Reads are level-triggered needs.
6. Deck KV is not for port-forward enablement owned by the deck listener engine.

## Details

### Permission

```toml
[caps."dev.lattice.deck.kv"]
version = 1
```

1. Declaring the capability grants only the app's own device-local scope.
2. No field can name another app's scope.
3. The install identity matches the worker KV concept after package signing.
4. TBD: How is install identity established before package signing?

### Scope model

```text
scope = (this deck, install identity, project)
```

| Shared by | Not shared by |
|---|---|
| Viewers of same app and project on this deck | Other decks |
| Viewer restarts on this deck | Other apps |
| Instances in same project on this deck | Other projects |

1. Deck KV survives deck restart.
2. It is device-local even when several decks view the same worker instance.
3. TBD: Is the scope removed when the app is uninstalled or project removed?
4. TBD: Are device-global or per-instance scopes added later?

### Methods

| Method | Effect on this deck |
|---|---|
| `put(key, value)` | Store or replace one value |
| `delete(key)` | Remove one key |

1. Calls execute locally on the viewing deck.
2. They require no worker round trip.
3. They may still fail locally because of permission, validation, or storage errors.
4. TBD: Are failures surfaced only through tagged capability errors?

### Needs

| Need | Env value |
|---|---|
| `DeckKv::prefix(prefix)` | `Got<&Entries>` for keys under `prefix` |

1. Values are opaque bytes to the platform.
2. Apps own encoding and schema evolution.
3. Entries reflect the current deck-local contents.
4. TBD: Are entries ordered by key?

### Limits

Limits mirror worker KV, proposed:

| Limit | Proposed value |
|---|---:|
| Key length | 256 bytes |
| Value length | 64 KiB |
| Total per scope | 1 MiB |

1. A write over a limit fails and changes nothing.
2. Larger data belongs in a platform file or cache contract, not KV.
3. TBD: What storage location and file format does the deck use?

### Appropriate uses

| Appropriate | Inappropriate |
|---|---|
| Per-device pane width preference | Shared expansion state |
| Device-specific compact mode | Secrets |
| Last local view mode | Port-forward enabled set |
| Small local UI choice | Data needed by runner replay |

### Boundary with platform stores

1. The deck port listener engine owns the enabled-forward set itself.
2. Apps read that state through `dev.lattice.deck.ports`.
3. Worker KV owns durable runner data and is specified in [../core/kv.md](../core/kv.md).
4. User settings own registered preferences and are specified in [../core/settings.md](../core/settings.md).
5. Apps must not duplicate these stores in Deck KV when the platform contract already owns them.

### Invariants

1. Deck KV data never reaches the worker.
2. An app never reads or writes another app's scope.
3. A write over a limit changes nothing.
4. Data does not synchronize across devices.
5. Deck KV contents never affect runner replay.

### Open questions

- TBD: What happens when several viewers of one app write the same key concurrently on one deck?
- TBD: Is there an atomic compare-and-set or batch operation?
- TBD: How is corrupt device-local data isolated or reset?
- TBD: Should keys be UTF-8 strings or opaque bytes?
- TBD: Does the capability expose total storage use to the app?
