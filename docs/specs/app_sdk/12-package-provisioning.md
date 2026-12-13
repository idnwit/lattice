# Package provisioning

Status: draft
Owns: built-in package identity, transfer from paired decks, worker cache durability, and version selection for v1.

Abstract: workers ship no app packages. Built-in packages are embedded in decks, provisioned automatically to paired workers, and cached durably so eager scoped reconciliation does not depend on a later user open. Packages are immutable content-addressed WASM bundles.

```mermaid
sequenceDiagram
    participant D as paired deck
    participant W as worker
    D->>W: package manifest inventory
    D->>W: missing package bytes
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
- PP-25: The manifest records the WIT package id and version used by WR-4 of [15-wasm-runtime.md](15-wasm-runtime.md); component bytes need not carry that identity.
- PP-26: The module file name `viewer.wasm` targets the `viewer` world, and the module file name `runner.wasm` targets the `runner` world.
- PP-27: Until canonical package bytes are specified, a host embedding a built-in package supplies the manifest-declared application id, application version, WIT package id/version, and module bytes to the runtime as verified metadata.

## Worker cache

- PP-7: The worker ships with no app packages.
- PP-8: The worker stores accepted packages in durable worker storage.
- PP-9: The cache survives `latticed` restart and worker reboot.
- PP-10: A package whose bytes or hash are unavailable is unavailable for reconciliation.
- PP-11: Cache eviction never removes a package required by an existing desired scope.

## Provisioning

- PP-12: A paired deck automatically offers its built-in package inventory after connecting, and the worker records it as desired inventory.
- PP-13: The worker requests only missing package bytes.
- PP-14: The worker verifies the content hash before installing bytes into its cache.
- PP-15: Provisioning is platform behavior and requires no user open intent.
- PP-16: v1 defines no user-initiated install or uninstall flow.
- TBD: which rpc methods and byte-transport frames carry inventory and package bytes?
- TBD: what is the canonical package byte/container encoding whose blake3 hash forms the package identifier?

## Version selection

- PP-17: The worker selects at most one package version for one application id at a time.
- PP-18: Scoped singleton keys use application id rather than package identifier per [00-instance-modes.md](00-instance-modes.md).
- PP-19: Higher manifest versions win selection; equal versions compare package identifiers lexicographically.
- PP-20: Replacing the selected package restarts affected scoped instances.
- PP-21: Pane-mode instances already running continue with their original package until they close.

## Deck viewer availability

- PP-22: Decks embed built-in viewer modules.
- PP-23: A deck lacking a viewer may fetch the selected package from the worker by hash.
- PP-24: Viewer fetch never causes the worker to treat a package as desired.

## Interim viewer resolution

Interim rule until R5 package provisioning ships: the deck resolves viewers from a deck-local built-in table.

| Directory record `app` | Deck behavior |
|---|---|
| In the built-in viewer table | Attach that table entry's viewer to the instance |
| Not in the table | Render the unavailable placeholder and attach no viewer |

- PP-28: The deck resolves a viewer by the directory record's application id in its deck-local built-in table.
- PP-29: The table never synchronizes to the worker.
- PP-30: A missing application id never fetches a package.
- PP-31: PP-22 through PP-24 replace this interim rule when provisioning ships.
- TBD: what are the cache size limit, eviction policy for unused packages, and transfer chunking rules?
