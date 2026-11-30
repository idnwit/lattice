# Capability: kv

Status: draft
Owns: durable key-value data of apps: worker KV (runners) and device KV (viewers).
Ids: `dev.lattice.kv` (runner side, worker) and `dev.lattice.deck.kv` (viewer side, deck), version 1. Decision: D62.

## Worker KV (`dev.lattice.kv`)

| Kind | Item |
|---|---|
| Method | `put(key, value)`, `delete(key)` (runner `ctx.call::<Kv>()`) |
| Need | `Kv::prefix(p)` → `Got<&Entries>` |

1. Scope: one per (install identity, project). Instances of the same app in the same project share it; nothing else does (amends D25).
2. Install identity is deck-independent: the app id plus the publisher key, once packages are signed. The worker stores it in the instance `meta`.
3. Until signing, built-in apps (D44) are trusted by id. A third-party package whose id collides with an installed app id is refused at install, on every deck. TBD: how is that collision checked across decks?
4. Writes run after commit, like every effect. Reads are needs; they are not replayed (18-capabilities.md › Determinism).
5. Limits (proposed): key at most 256 B, value at most 64 KiB, 1 MiB per scope.
6. Location: the `latticed` data dir (D62). Never `latticed-proc`, which is frozen.
7. TBD: is a scope removed when the app is uninstalled, or the project removed?
8. TBD: per-instance or per-worker scopes too?

## Device KV (`dev.lattice.deck.kv`)

| Kind | Item |
|---|---|
| Method | `put(key, value)`, `delete(key)` (viewer `cx.call::<DeckKv>()`) |
| Need | `DeckKv::prefix(p)` → `Got<&Entries>` |

1. Scope: one per (install identity, project) on this deck. It never leaves the deck.
2. Use: an app's own device-local choices. The enabled port set is not here: the listener engine keeps it in its own host store ([deck-ports.md](deck-ports.md)).
3. Limits: as worker KV (proposed). TBD: storage location in the deck data dir?

## Permission

Declaring `[caps."dev.lattice.kv"]` or `[caps."dev.lattice.deck.kv"]` grants the app's own scope. There is no field for another app's scope.

## Invariants

1. An app never reads or writes another app's scope. Check: test `kv_scopes_never_cross_apps`.
2. A write over a limit fails and changes nothing. Check: test `a_kv_write_over_the_limit_changes_nothing`.
3. A third-party package with an installed id is refused. Check: test `a_package_with_a_taken_id_is_refused`.
