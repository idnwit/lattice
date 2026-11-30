# lattice-package

App packages: what a deck ships and a worker runs (D44).

## Responsibilities

A package is one blob: the manifest (from `app.toml`), the runner module (`runner.wasm`), and the
viewer module (`viewer.wasm`). Its id is the blake3 hash of its bytes, so a worker that fetched it
from a deck checks it before running it ([`Package::verify`]). Built-in apps are packaged at build
time (`lattice-builtin-apps`) and embedded in the deck; an app installed later travels the same way.

Not responsible for:

- Building wasm modules (`lattice-builtin-apps` `build.rs`) or running them (`lattice-wasm`).
- Fetching packages over the link (`BlobRequest` → `Blob`).
- Expanding [`SHELL_TOKEN`] or spawning processes; the worker host resolves templates (D45).

## Design

Contract: `docs/architecture/06-apps.md` › Distribution, Manifest (`app.toml`).

- [`Manifest`], [`SpawnTemplate`]: `app.toml`. `Manifest::from_toml` with feature `toml`, for
  build scripts only: hosts read packages, never TOML.
- [`Package`]: manifest, runner and viewer modules; [`hash`], [`Package::verify`].
- [`SHELL_TOKEN`]: `$SHELL`, the only argv expansion (the user's login shell, else `/bin/sh`).
- [`PackageError`]: why a package or manifest is refused.

Encoding: postcard of [`Package`] (D19).

TBD: chunking for packages over one sync frame (1 MiB, `lattice-sync-proto`)?
TBD: signatures for third-party apps (06-apps.md, Permissions)?

## Usage

```rust
use lattice_app::AppId;
use lattice_package::{Manifest, Package, SpawnTemplate};

let manifest = Manifest {
    id: AppId::try_new("dev.example.term")?,
    name: "Term".to_owned(),
    version: "0.1.0".to_owned(),
    spawn: vec![SpawnTemplate { name: "shell".to_owned(), argv: vec!["/bin/sh".to_owned()] }],
};
# let (runner, viewer) = (b"\0asm".to_vec(), b"\0asm".to_vec());
let bytes = Package::new(manifest, runner, viewer).encode()?;
let hash = lattice_package::hash(&bytes);
let package = Package::verify(&hash, &bytes)?; // what a worker does with a fetched blob
assert_eq!(package.manifest.template("shell").map(|t| t.argv.len()), Some(1));
// One changed byte no longer matches the hash.
let mut bad = bytes.clone();
bad[0] ^= 1;
assert!(Package::verify(&hash, &bad).is_err());
# Ok::<(), Box<dyn std::error::Error>>(())
```

## Errors

[`PackageError`] codes are stable ([`PackageError::code`]):

| Variant | Code | When |
|---|---|---|
| `HashMismatch` | `package.hash_mismatch` | The bytes do not hash to the id they were fetched for |
| `Decode` | `package.decode` | The bytes are not a package |
| `Encode` | `package.encode` | A manifest field postcard cannot write |
| `Manifest` | `package.manifest` | `app.toml` does not parse, misses a field, has a non reverse-DNS id, or an empty argv |
