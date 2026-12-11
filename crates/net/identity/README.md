# `lattice-identity`

Node identity keys, validation, and public-key conversion
(docs/specs/core/01-connectivity.md, CX-32, CX-44).

## Responsibilities

- `NodeKey`: the node's ed25519 secret seed, zeroized on drop and redacted in `Debug`;
  derives the public `NodeId` and signs domain-agnostic messages with raw deterministic
  ed25519. Callers own domain separation by choosing the exact message they sign.
  `Clone` is a controlled composition-only duplication: every clone is another owned
  zeroizing `NodeKey`, and no unzeroized seed copy is exposed.
- `X25519Secret`: the X25519 static secret, the first 32 bytes of SHA-512 of the seed,
  unclamped and clamped by X25519 at every use (CX-32); zeroized and redacted. Its
  `as_bytes` is sensitive key material exposed only because the Noise implementation's
  external `snow` boundary requires raw key bytes — an inward crypto-implementation
  export, never a general-purpose one.
- `verify_signature`: the identity-owned signature verification boundary. It applies
  the CX-44 validity rule first and then strict ed25519 verification, so consumers never
  parse a `VerifyingKey` independently of the connectivity identity rules.
- `x25519_public`: the canonical ed25519 → X25519 public-key image of a node identity,
  equivalent to libsodium `crypto_sign_ed25519_pk_to_curve25519`, rejecting non-canonical,
  small-order and non-main-subgroup encodings (CX-44). This is the validity rule every
  consumer of a `NodeId` relies on before using the identity for connectivity.

## Not responsible for

- Any protocol domain separation, handshake, or wire format: relay connect proofs live in
  the crypto implementation, Noise handshake math in the Noise implementation. This crate
  knows key math only.
