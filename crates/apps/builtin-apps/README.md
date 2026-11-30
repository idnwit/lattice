# lattice-builtin-apps

Built-in app packages, built to wasm and embedded at build time (D44).

## Responsibilities

`build.rs` builds the runner and viewer of every sibling crate with an `app.toml`
(`crates/apps/*/`) to wasm and packs them with that `app.toml` (`lattice-package`). The deck lists
these apps in its `+` menu and serves the bytes to a worker that asks for them (`BlobRequest`).

Not responsible for:

- Shipping apps to workers by linking: workers never link this crate. They ship no app.
- Loading or running the modules (`lattice-wasm`).

## Design

Contract: `docs/architecture/06-apps.md` › Distribution.

- `build.rs`: for each sibling folder with an `app.toml`, builds the crate twice for
  `wasm32-unknown-unknown` (release, `--no-default-features`): once with feature `runner` into
  `target/apps/runner`, once with `viewer` into `target/apps/viewer`. It packs `app.toml`,
  `runner.wasm`, and `viewer.wasm`, writes the package to `OUT_DIR`, and lists it in
  `builtin.rs`. The nested cargo has its own target dir, so it does not wait on the outer lock.
- [`PACKAGES`]: every embedded package, as a [`Builtin`] (id, name, hash, bytes).
- [`by_id`]: the built-in app with an app id.
- [`by_hash`]: the built-in package with a hash: what a deck answers a `BlobRequest` with.
- [`Builtin::package`]: the package id as a `lattice_app::PackageHash`.

## Usage

```rust
for app in lattice_builtin_apps::PACKAGES {
    let _menu_entry = (app.id, app.name);
}
let echo = lattice_builtin_apps::by_id("dev.lattice.echo");
if let Some(echo) = echo {
    assert_eq!(lattice_builtin_apps::by_hash(&echo.package()).map(|b| b.id), Some(echo.id));
}
```

## Invariants

- [`Builtin::hash`] is the blake3 of [`Builtin::bytes`], and the bytes decode as a
  `lattice_package::Package` whose manifest id is [`Builtin::id`].
- A change to the app contract crates, `lattice-state`, `Cargo.lock`, or an app folder rebuilds
  the packages.
