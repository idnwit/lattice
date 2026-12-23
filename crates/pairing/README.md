# lattice-pairing

Pairing payload validation, minimal `config.toml` persistence, and owner-only identity-key persistence.

```rust,no_run
use lattice_pairing::{
    Config, Role, load_or_create_identity, parse_payload, render_config_payload, save_config,
};
use lattice_link_contract::Chain;
use std::net::SocketAddr;
use std::path::Path;

fn pair(data_dir: &Path, payload: &str) -> lattice_pairing::Result<()> {
    let key = load_or_create_identity(data_dir)?;
    // A worker advertises at least one chain; construction enforces it.
    let chain = Chain::direct("192.0.2.1:9000".parse::<SocketAddr>().expect("valid addr"));
    let mut config = Config::new(Role::Worker, vec![chain], None)?;
    let pin = parse_payload(payload, key.node_id(), config.role())?;
    config.upsert_peer(pin)?;
    save_config(data_dir, &config)?;

    // The validated rendering path: only a spec-valid payload can come out.
    let mine = render_config_payload(&config, &key);
    assert!(mine.ends_with('\n'));
    Ok(())
}
```

Construction and mutation are fallible and enforce exactly the invariants of `Config::parse` — worker nodes advertise at least one chain and no configuration carries more than `MAX_CONFIG_CHAINS` (16), the optional `[node] name` follows the pairing name rules and becomes the `lattice pair` payload name (PAIR-34), and a deck's pinned peers always carry dialable addresses (PAIR-8/9/16) — so a valid in-memory configuration always roundtrips through `config.toml`. `upsert_and_save_config` validates, serializes, and atomically persists the candidate before memory changes: a failed write never diverges memory from disk.

A payload of an open invite also carries `secret` (32 lowercase hexadecimal characters, rendered last by `render_invite_payload`). `parse_payload` puts it on the `PeerPin`; a `Config` never holds or writes it, and `Debug` redacts it.

The optional `[relay] addr` (PAIR-36 to PAIR-42) is `Config::relay()`: a `udp://host:port` string with an IP-literal host and a nonzero port, anything else `config.parse`. A DNS host is refused until the PAIR-37 open question is decided. The relay endpoint never enters a rendered payload, and every rewrite of a worker config keeps it. A deck has no relay setting: a `[relay]` table an earlier version wrote never fails its load, and the next rewrite drops it (PAIR-76, PAIR-77).

Identity creation uses direct fallible OS randomness (`identity.io` on failure) and never exposes an empty or partial `identity.key`: the seed is written to an owner-only temporary file, fsynced, and published by an atomic hard-link-if-absent, so concurrent creators either win the link or read the winner and crash recovery never sees a truncated final file. Generated and read seed buffers are zeroized. An existing Unix identity key file with looser than owner-only permissions is an `identity.io` failure (PAIR-24).

Stable failure classes are available as `PairingError::code()` (`pair.json`, `config.duplicate`, `identity.corrupt`, and the other classes in `docs/specs/core/07-pairing.md`).
