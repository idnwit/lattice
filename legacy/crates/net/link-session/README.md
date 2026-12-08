# lattice-link-session

The session crypto of the link (D64): the Noise_IK handshake, its macs and cookies, the
handshake budget, and the sessions that seal and open `DATA`. Sans-IO, no peers. `lattice-link`
is its one user.

## Responsibilities

- [`crypto`]: the `CryptoResolver` that gives `snow` only what
  `Noise_IK_25519_ChaChaPoly_BLAKE2s` needs (X25519 on `curve25519-dalek` with the all-zero
  check, ChaChaPoly, BLAKE2s), and WireGuard's keyed hashes and cookie sealing
  (16-link-handshake.md, rules 5, 9, 10, 12).
- [`noise`]: `INIT` and `RESP` with their payload and macs (rules 7–11). A `HandshakeState`
  that fails is dropped, never reused.
- [`budget`]: the handshake budget and its shares, the per-source limits, and the cookie
  secret (rules 10, 14–17, 22).
- [`session`]: one session's keys, counters and replay window, and its age (rules 12,
  19–21, 24–25).
- [`origin`]: where a link frame came from, and the DoS source it counts against (rules 10,
  16, 37).
- [`entropy`]: the randomness, the OS in production and a seed in tests.

Owner docs: `docs/architecture/15-link.md` (Crypto crate, Edges),
`docs/architecture/16-link-handshake.md`.

Not responsible for:

- Link peers, their `PeerAddr`s, the dial flow, relays and timers: `lattice-link`.
- The link wire: `lattice-relay-proto` encodes `INIT`, `RESP`, `COOKIE_REPLY` and `DATA`.
- I/O, clocks and randomness. Every call takes `now`; [`entropy::Entropy`] is injected.

## Design

- Every crypto primitive comes through this crate's resolver; `snow`'s default resolver is
  never built, so the dependency bans (`deny.toml`) keep the primitives to one set.
- Strict-tier lints crate-wide: no indexing, unchecked arithmetic or truncating casts.
- The crate imports no async runtime, socket or clock (test `crate_has_no_io_imports`;
  .rules/verification.md, rule 2).
