# lattice-conn

The connection layer (D66): one `connect` call for pairing and for every later connect, and
the signing of requests by the key the caller holds.

## Responsibilities

- [`connect`]: resolve a worker's [`lattice_sync_proto::Contact`], reach it through the link's dial flow
  (`LinkHandle::reach`, which punches to direct by the `direct` setting), and open the
  transport connection pinned to the worker NodeId.
- [`Identity`]: `Pair{pair_id, pair_key}` (the one-time key of connect info, used to pair) or
  `Deck{key}` (the deck private key, used for every later connect). `deck_id` is the deck's
  NodeId, a function of its public key.
- Sign and verify a request: [`Identity::sign`] makes a [`Signed`] with a keyed hash under the
  pair-key or an ed25519 signature by the deck key, whichever the identity holds.
  [`Signed::verify`] checks it against the record that the sender's id names ([`Record`]).
- The pair request: [`pair_mac`], [`verify_pair`] and the client round trip [`request_pair`].

Not responsible for:

- The dial race, handshakes, relays or punching: `lattice-link`.
- QUIC: `lattice-quic`. This crate is generic over `Transport`.
- Storing keys or allowlists, and the pairing server: the hosts.

## Design

Owner specs: `docs/architecture/15-link.md` › Connection layer; `docs/specs/core/01-connectivity.md`.
The mac covers a context string and every field of the request, length-prefixed, so changing
any field fails it. Checks compare in constant time.

## Errors

[`ConnectError`] and [`PairError`] carry stable codes (`transport.unresolved`,
`transport.unreachable`, `pair.denied`, `pair.timeout`, ...). Neither holds a key or peer bytes.
