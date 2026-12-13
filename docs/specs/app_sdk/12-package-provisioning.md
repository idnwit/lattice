# Package provisioning

Status: draft
Owns: built-in package identity, transfer from paired decks, worker cache durability, and version selection for v1.

Abstract: workers ship no app packages. Built-in packages are embedded in decks, provisioned automatically to paired workers, and cached durably so eager scoped reconciliation does not depend on a later user open. Packages are immutable content-addressed WASM bundles. The manifest lives in [12-package-manifest.md](12-package-manifest.md), and the `pkg` method payloads in [12-package-rpc.md](12-package-rpc.md).

```mermaid
sequenceDiagram
    participant D as paired deck
    participant W as worker
    D->>W: pkg.inventory
    W->>D: pkg.get for each missing package
    W->>W: verify hash and persist cache
    W->>W: reconcile scoped instances
```

## Package identity

- PP-1: A package contains one manifest, one runner module when present, and one viewer module.
- PP-2: A package identifier is the lowercase hex content hash of its canonical package bytes.
- PP-3: Package bytes are immutable; a changed build has a different identifier.
- PP-4: One package declares one application id, version, and instance mode.
- PP-5: v1 accepts built-in trusted packages only.
- PP-6: A package changing the instance mode of an existing application id is invalid in v1.

## Worker cache

- PP-7: The worker ships with no app packages.
- PP-8: The worker stores accepted packages in durable worker storage.
- PP-9: The cache survives `latticed` restart and worker reboot.
- PP-10: A package whose bytes or hash are unavailable is unavailable for reconciliation.
- PP-11: Cache eviction never removes a package required by an existing desired scope.
- PP-54: A worker opens a cache directory only when it is empty or carries the worker's cache marker.
- PP-55: One worker process owns a cache directory at a time.
- PP-56: The worker deletes only its own temporary files and package files that fail PP-14 or PP-37 verification.
- PP-57: A package file the worker cannot read stays on disk and is unavailable per PP-10.

## Provisioning

- PP-12: A paired deck automatically offers its built-in package inventory after connecting, and the worker records it as desired inventory.
- PP-13: The worker requests only missing package bytes.
- PP-14: The worker verifies the content hash before installing bytes into its cache.
- PP-15: Provisioning is platform behavior and requires no user open intent.
- PP-16: v1 defines no user-initiated install or uninstall flow.

## Version selection

- PP-17: The worker selects at most one package version for one application id at a time.
- PP-18: Scoped singleton keys use application id rather than package identifier per [00-instance-modes.md](00-instance-modes.md).
- PP-19: The higher manifest version wins selection by semantic-version precedence.
- PP-51: Among versions of equal precedence, the lexicographically greatest package identifier wins.
- PP-20: Replacing the selected package restarts affected scoped instances.
- PP-52: PP-20 also restarts a `failed` scoped instance with a fresh WR-55 failure count of [15-wasm-runtime.md](15-wasm-runtime.md).
- PP-21: Pane-mode instances already running continue with their original package until they close.

## Deck viewer availability

- PP-22: Decks embed built-in viewer modules.
- PP-23: A deck lacking a viewer may fetch the selected package from the worker by hash.
- PP-24: Viewer fetch never causes the worker to treat a package as desired.

## Module identity

- PP-25: The manifest records the WIT package id and version used by WR-4 of [15-wasm-runtime.md](15-wasm-runtime.md); component bytes need not carry that identity.
- PP-26: The module file name `viewer.wasm` targets the `viewer` world, and the module file name `runner.wasm` targets the `runner` world.
- PP-27: A host takes the application id, application version, WIT package id and version, and module bytes only from verified canonical package bytes.
- PP-28 to PP-31: removed in R5, replaced by PP-46 through PP-49.

## Canonical package bytes

| Field | Type | Meaning |
|---|---|---|
| `manifest` | `Manifest` | The canonical manifest record of [12-package-manifest.md](12-package-manifest.md) |
| `runner` | option of bytes | The `runner.wasm` module, present per MF-6 of [12-package-manifest.md](12-package-manifest.md) |
| `viewer` | bytes | The `viewer.wasm` module |

- PP-32: Canonical package bytes are the canonical postcard encoding of the record above, fields in table order, per RPC-35 of [../core/03-rpc.md](../core/03-rpc.md).
- PP-33: The content hash of PP-2 is blake3, so a package identifier is the 64 lowercase hex characters of a 32-byte blake3 hash.
- PP-34: The `manifest` field uses the PP-32 encoding rules, so the package identifier covers the manifest canonically.
- PP-35: Authors write the manifest as TOML, and a build step converts it into the `Manifest` record.
- PP-36: TOML manifest text never appears in package bytes or on the wire.
- PP-37: A receiver decodes package bytes, re-encodes them, and rejects them when the re-encoding differs, even if the hash matches.

## Cache bounds

| Constant | Meaning | Value |
|---|---|---|
| `PKG_MAX_CACHED_PACKAGES` | largest number of packages in one worker cache | code const |
| `PKG_MAX_CACHE_BYTES` | largest total canonical package bytes in one worker cache | code const |

- PP-38: v1 workers never evict cached packages.
- PP-39: `PKG_MAX_CACHE_BYTES >= MAX_PACKAGE_BYTES` of [12-package-rpc.md](12-package-rpc.md).
- PP-40: `PKG_MAX_CACHED_PACKAGES >= PKG_MAX_INVENTORY` of [12-package-rpc.md](12-package-rpc.md).
- PP-41: The worker refuses to install a new package whose install would exceed either bound.
- PP-42: A refused package stays unavailable per PP-10.

## Provisioning methods

- PP-43: The deck offers its inventory through `pkg.inventory`.
- PP-44: Each new inventory replaces the worker's desired inventory, so the latest wins.
- PP-45: The worker requests each missing package from the deck through `pkg.get`.
- PP-58: The worker requests and installs only packages in its current desired inventory, so bytes arriving after a newer inventory dropped their package are discarded.

## Viewer resolution

| Directory record `package` | Deck behavior |
|---|---|
| Embedded in the deck | Attach that package's viewer |
| Not embedded | Fetch the package from the worker per PP-23, then attach its viewer |
| Fetch fails or verification fails | Render the unavailable placeholder and attach no viewer |

- PP-46: The deck selects a viewer by the directory record's package identifier.
- PP-47: Viewer selection never synchronizes to the worker.
- PP-48: A package the deck cannot obtain and verify renders the unavailable placeholder.
- PP-49: The deck fetches a missing viewer package through `pkg.get`.
- PP-50: A worker serves `pkg.get` only for a package it currently selects or desires.

## Open questions

- TBD: which eviction policy replaces `cache_full` refusal once eviction exists?
