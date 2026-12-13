# Deck viewer packages

Status: draft
Owns: how a deck resolves, fetches, caches, and loads the viewer package of one directory record.

Abstract: this child of [12-package-provisioning.md](12-package-provisioning.md) owns the deck side of package availability. A deck selects each instance's viewer by the package identifier of its directory record per [11-instance-directory.md](11-instance-directory.md). Embedded and cached packages load locally; a missing package is fetched from the worker by hash through `pkg.get` of [12-package-rpc.md](12-package-rpc.md). Every failure renders the unavailable placeholder, and nothing the deck fetches becomes desired on the worker.

```mermaid
sequenceDiagram
    participant D as deck
    participant W as worker
    D->>W: pkg.inventory { embedded packages }
    W-->>D: /instances record { app, package }
    D->>D: resolve package: embedded, cached, or missing
    D->>W: pkg.get { id } for one missing package
    W-->>D: ok(package bytes) or unknown_package
    D->>D: verify, cache, compile, attach viewer
```

## Embedded and fetched viewers

- PP-22: Decks embed built-in viewer modules.
- PP-23: A deck lacking a viewer may fetch the selected package from the worker by hash.
- PP-24: Viewer fetch never causes the worker to treat a package as desired.
- PP-58: The deck's `pkg.inventory` offer of PP-43 lists only its embedded packages, never cached ones.
- PP-74: A deck answers `pkg.get` with the bytes of each package it embeds, so the worker's PP-45 requests succeed.
- PP-75: A deck answers `unknown_package` to `pkg.get` for any package it does not embed.

## Viewer resolution

| Directory record `package` | Deck behavior |
|---|---|
| Embedded in the deck | Attach that package's viewer |
| In the deck cache | Attach that package's viewer without a fetch |
| Neither | Fetch the package from the worker per PP-23, cache it, then attach its viewer |
| Not a package identifier | Render the unavailable placeholder and attach no viewer |
| Fetch, verification, or viewer compile fails | Render the unavailable placeholder and attach no viewer |

- PP-46: The deck selects a viewer by the directory record's package identifier.
- PP-47: Viewer selection never synchronizes to the worker.
- PP-48: A package the deck cannot obtain and verify renders the unavailable placeholder.
- PP-49: The deck fetches a missing viewer package through `pkg.get`.
- PP-59: A package whose manifest application id differs from the record's `app` renders the unavailable placeholder.
- PP-60: A record whose `app` names no state schema the deck knows per ID-29 renders the unavailable placeholder.
- PP-61: A viewer module that fails to compile renders the unavailable placeholder.
- PP-62: While a fetch or compile for its package is pending, a placement shows no viewer content.
- PP-76: A deck compiles a viewer module asynchronously, so a compile never delays a frame update.

## Deck cache

- PP-63: The deck keeps each fetched package that passes PKR-12 in a deck cache.
- PP-64: Bytes that fail PKR-12 never enter the deck cache.
- PP-65: A cached package resolves like an embedded one, so a later connection fetches it no more.
- PP-70: A deck caches a fetched package only after its manifest application id matches the requesting record's `app` per PP-59.
- PP-71: The deck cache holds at most `DECK_MAX_CACHED_PACKAGES` packages and `DECK_MAX_CACHE_BYTES` canonical package bytes.
- PP-72: A fetched package whose install would exceed either bound stays uncached and renders the unavailable placeholder.
- PP-73: `DECK_MAX_CACHE_BYTES >= MAX_PACKAGE_BYTES` of [12-package-rpc.md](12-package-rpc.md).

| Constant | Meaning | Value |
|---|---|---|
| `DECK_MAX_CACHED_PACKAGES` | largest number of fetched packages in one deck cache, and of missing packages one worker connection tracks | code const |
| `DECK_MAX_CACHE_BYTES` | largest total canonical bytes of fetched packages in one deck cache | code const |

## Fetch policy

- PP-66: A deck has at most one viewer `pkg.get` in flight per worker connection.
- PP-67: A deck fetches each missing package at most once per worker connection, however many records name it.
- PP-68: A deck fails a viewer `pkg.get` that has no response within `PKG_FETCH_DEADLINE` of [12-package-rpc.md](12-package-rpc.md).
- PP-69: A failed fetch leaves its package unavailable for the rest of that worker connection.
- PP-77: A missing package past `DECK_MAX_CACHED_PACKAGES` waiting or failed packages of one worker connection renders the unavailable placeholder without a fetch.

## Open questions

- TBD: does the deck cache persist across deck restarts, and which eviction replaces the PP-72 refusal?
- TBD: when may a deck retry a failed viewer fetch within one worker connection?
