# Package RPC

Status: draft
Owns: the exact canonical postcard request, response, and application-error schemas of the `pkg` methods, and the package byte bound.

Abstract: this child of [12-package-provisioning.md](12-package-provisioning.md) defines the byte-exact payloads that carry package inventory and package bytes. Provisioning, caching, and selection semantics stay in the parent; framing and close semantics follow [../core/03-rpc.md](../core/03-rpc.md). One package always travels in one response frame, so no chunking exists in v1.

```mermaid
sequenceDiagram
    participant D as deck
    participant W as worker
    D->>W: pkg.inventory { packages }
    W-->>D: ok
    W->>D: pkg.get { id } for each missing id
    D-->>W: ok(package bytes)
    D->>W: pkg.get { id } for a missing viewer
    W-->>D: ok(package bytes) or unknown_package
```

## Method schemas

- PKR-1: Request and response payloads encode as canonical postcard per RPC-35 of [../core/03-rpc.md](../core/03-rpc.md).
- PKR-2: Request records encode the fields in table order, normative byte-for-byte.
- PKR-3: Both methods are one-shot calls per RPC-17 of [../core/03-rpc.md](../core/03-rpc.md).

| Method | Caller → callee | Request record | `ok` payload |
|---|---|---|---|
| `pkg.inventory` | deck → worker | `{ packages: list<string> }` | unit, with no bytes after the variant tag |
| `pkg.get` | either direction | `{ id: string }` | `list<u8>` holding canonical package bytes |

- PKR-4: Every `packages` entry and every `id` is a package identifier in the encoding of PP-2 of [12-package-provisioning.md](12-package-provisioning.md).
- PKR-5: `packages` holds at most `PKG_MAX_INVENTORY` entries.
- PKR-6: Every method response is a method-specific enum whose variant `0 = ok` carries the table's ok payload and whose variant `1 = error` carries `PkgError`, normative byte-for-byte.
- PKR-7: Method response enums are append-only, and existing variant indices never change or recycle.
- PKR-8: A request that fails canonical postcard or type-shape decoding resets the call stream per [../core/03-rpc.md](../core/03-rpc.md) and never produces a `PkgError` response.

## Errors

- PKR-9: Enum `PkgError` encodes with exactly these variants in this order, normative byte-for-byte and append-only — `0 = unknown_package`, `1 = invalid_request`, `2 = cache_full`.

| Variant | Method | Rejection meaning |
|---|---|---|
| `unknown_package` | `pkg.get` | The callee holds no package with the requested id, or a worker callee may not serve it per PP-50 of [12-package-provisioning.md](12-package-provisioning.md) |
| `invalid_request` | both | A decodable request breaks PKR-4 or PKR-5 |
| `cache_full` | `pkg.inventory` | Caching the inventory's missing packages would exceed `PKG_MAX_CACHED_PACKAGES` of [12-package-provisioning.md](12-package-provisioning.md) |

- PKR-16: A `pkg.inventory` answered with `error` leaves the worker's desired inventory unchanged.

## Transfer rules

- PKR-10: One `pkg.get` response frame carries exactly one whole package.
- PKR-11: A callee never answers `pkg.get` with bytes whose blake3 hash differs from the requested id.
- PKR-12: A receiver uses returned bytes only after they pass PP-14 and PP-37 of [12-package-provisioning.md](12-package-provisioning.md).

## Constants

| Constant | Meaning | Value |
|---|---|---|
| `MAX_PACKAGE_BYTES` | largest canonical package byte sequence | code const |
| `PKG_MAX_INVENTORY` | largest `packages` list of one `pkg.inventory` request | code const |

- PKR-13: The encoded `pkg.get` `ok` response of a `MAX_PACKAGE_BYTES` package fits one `MAX_FRAME_LEN` frame of [../core/03-rpc.md](../core/03-rpc.md).
- PKR-14: The encoded `pkg.inventory` request of `PKG_MAX_INVENTORY` identifiers fits one `MAX_FRAME_LEN` frame.
- PKR-15: A package whose canonical bytes exceed `MAX_PACKAGE_BYTES` is invalid and never transfers.

## Open questions

- TBD: when does a worker retry a failed or reset `pkg.get` for a missing package?
