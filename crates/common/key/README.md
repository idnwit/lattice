# lattice-key

Node identity: the ed25519 key every worker and deck holds.

## Responsibilities

- A [`NodeId`] is a node's ed25519 public key. It is also its transport address
  (`docs/architecture/03-identity-security.md`).
- A [`NodeKey`] is the secret half. It signs relay registrations and sync changes.
- The text form of a [`NodeId`] (D48): 64 hex digits, for the CLI, files and logs.

Not responsible for:

- I/O. Callers load secret bytes from disk or the Keychain and generate them from the OS RNG.
- The device list, content keys and pairing. They live in `lattice-identity` (not yet created).

## Design

- [`NodeId`]: public key, `Copy`, ordered, serde as 32 raw bytes ([`NODE_ID_LEN`]).
  `Display` prints 64 lowercase hex digits; `FromStr` also accepts upper case.
  `Debug` prints a short hex prefix.
- [`NodeKey`]: signing key with a redacting `Debug` that shows only its [`NodeId`].
- [`SecretKeyBytes`]: 32 secret bytes. `Debug` never prints them.
- [`Signature`]: 64-byte ed25519 signature.
- [`NodeId::verify`] uses strict ed25519 verification.

## Usage

```rust
use lattice_key::{NodeId, NodeKey, SecretKeyBytes};

let key = NodeKey::from_secret(SecretKeyBytes::new([7; 32]));
let sig = key.sign(b"hello");
assert!(key.node_id().verify(b"hello", &sig).is_ok());

let text = key.node_id().to_string();
assert_eq!(text.parse::<NodeId>(), Ok(key.node_id()));
```

## Errors

[`KeyError`] covers an invalid public key, a bad signature and bad node id text. Each variant
has a stable [`KeyError::code`] (`key.invalid_public_key`, `key.bad_signature`, `key.bad_text`).

## Invariants

- The node key never raw-signs attacker-chosen bytes. Every caller signs a message of its own
  fixed structure: the TLS 1.3 `CertificateVerify` content, the relay `REGISTER` fields, the
  stateless reset context. `lattice-quic` derives its stateless reset key from a signature
  (`docs/architecture/12-node.md`, rule 15). Do not add a caller that signs peer-chosen bytes.
- Secret bytes never appear in `Debug` output.
