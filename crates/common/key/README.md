# lattice-key

Node identity: the ed25519 key every worker and deck holds.

## Responsibilities

- A [`NodeId`] is a node's ed25519 public key. It is also its transport address
  (`docs/architecture/03-identity-security.md`).
- A [`NodeKey`] is the secret half. It signs relay registrations and sync changes.
- The text form of a [`NodeId`] (D48): 64 hex digits, for the CLI, files and logs.
- The node key on the link (D64, `docs/architecture/16-link-handshake.md` › Keys): its X25519
  image ([`NodeKey::x25519_secret`], [`NodeId::x25519_public`]) and the `tag` of a trusted
  pair ([`NodeKey::tag_key`], [`TagKey::tag`]).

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
- [`X25519Secret`]: the first 32 bytes of SHA-512 of the seed, unreduced and unclamped;
  X25519 clamps it on every use (rule 2). [`NodeId::x25519_public`] is the Montgomery form of
  the NodeId, only for a canonical, torsion-free point not of small order (rule 4). `A` and
  `−A` share one X25519 key. Known-answer tests check both against libsodium's
  `crypto_sign_ed25519_pk_to_curve25519` and `crypto_sign_ed25519_sk_to_curve25519`.
- [`TagKey`]: BLAKE2s-256 of `"lattice/1 link tag key"` and the static-static Diffie-Hellman,
  the same on both sides. [`TagKey::tag`] is keyed BLAKE2s with an 8-byte output
  (RFC 7693 `nn` = 8) over `"lattice/1 link tag"`, the responder's static key, the
  `ephemeral` and the `sender` (rule 11). An all-zero Diffie-Hellman is refused (rule 5).
- [`TagKey::verify`] compares a `tag` in constant time, as the link compares its macs
  (16-link-handshake.md, rule 14).
- [`X25519Secret`] and [`TagKey`] have a redacting `Debug` and are wiped on drop; `tag_key`
  wipes its scalar and Diffie-Hellman temporaries.

## Key uses

One node key serves every use below. Each ed25519 signature has its own context. The two
X25519 uses share one input: the static-static Diffie-Hellman feeds both Noise's `ss` and
`tag_key`. They are domain-separated: `tag_key` hashes the result one way behind its own
label (`lattice/1 link tag key`), so it reveals nothing of the `ss` input to the handshake:

| Use | Crate | How |
|---|---|---|
| TLS 1.3 raw public key | `lattice-quic` | ed25519 `CertificateVerify`, ALPN `lattice/1` |
| Relay `REGISTER` | `lattice-relay-proto` | ed25519 signature over its fields (Relay rule 17) |
| Stateless reset key | `lattice-quic` | ed25519 signature over `lattice/1 quic stateless reset` (12-node.md, rule 15) |
| `CANDIDATES` (D63) | `lattice-relay-proto` | ed25519 signature behind `lattice/1 candidates`; replaced by a session record at D64 step 7 |
| Link static key (D64) | `lattice-link` | X25519 image; the handshake signs nothing (16-link-handshake.md, rules 2–3) |
| Link `tag` (D64) | `lattice-link` | [`TagKey`] from the X25519 static-static Diffie-Hellman (rule 11) |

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

[`KeyError`] covers an invalid public key, a bad signature, bad node id text, a NodeId that is
no link key and a non-contributory Diffie-Hellman. Each variant has a stable [`KeyError::code`]
(`key.invalid_public_key`, `key.bad_signature`, `key.bad_text`, `key.invalid_link_key`,
`key.not_contributory`).

## Invariants

- The node key never raw-signs attacker-chosen bytes. Every caller signs a message of its own
  fixed structure: the TLS 1.3 `CertificateVerify` content, the relay `REGISTER` fields, the
  stateless reset context. `lattice-quic` derives its stateless reset key from a signature
  (`docs/architecture/12-node.md`, rule 15). Do not add a caller that signs peer-chosen bytes.
- Secret bytes never appear in `Debug` output.
