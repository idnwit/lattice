# lattice-relay-proto

The relay protocol: one UDP socket, first byte demultiplexes.

## Responsibilities

- The relay wire format: [`RelayMsg`], [`encode`], [`decode`], [`classify`].
- Peer control: [`PeerMsg`], `PEER_PING` and `PEER_PONG` (`docs/architecture/13-path-control.md`; D58).
- Link frames (D64, `docs/architecture/16-link-handshake.md` › Wire): [`LinkMsg`] with
  [`LinkInit`] (185 bytes), [`LinkResp`] (89), [`LinkCookieReply`] (61), [`LinkData`]
  (29 + n) and `UNKNOWN_INDEX` (5), and the session records a `DATA` seals: [`LinkRecord`]
  (`CONFIRM`, `PING`, `PONG`, `CANDIDATES`, `CANDIDATES_ACK`). A `CANDIDATES` record carries a
  [`Candidates`] list of at most [`MAX_CANDIDATES`] addresses for hole punching (D63, amended
  by D64: the session authenticates it, so it has no signature).
- The server side: [`RelayEngine`] owns the token table (`token → (node_id, src addr, expiry)`)
  and turns one datagram into what to send.
- The client side: [`RelayClient`] registers, keeps alive, wraps `SEND` and unwraps `RECV`.
- The relay probe of the dial rule: [`encode_probe`], [`probe_answer`] (Relay rule 29).

Owner specs: `docs/architecture/01-transport.md` › Relay wire format;
`docs/architecture/08-infrastructure.md` › Relay.

Not responsible for:

- I/O, clocks or randomness. Everything here is sans-IO. `lattice-relay` drives
  [`RelayEngine`] from a UDP loop; `lattice-link` drives [`RelayClient`] inside its `NetCore`.
- QUIC packet contents. The relay forwards opaque QUIC packets. It never decrypts and never
  decides who may connect.
- Link crypto. The link frames are framing only: keys, sealed parts, the `tag`, the macs and
  the cookie are opaque bytes here. `lattice-link` seals and checks them; the X25519 image of
  the node key and the `tag` live in `lattice-key`. This crate takes no crypto crate beyond
  `blake3` for the relay's `REGISTER` cookie.

## Design

- First byte: `0x00–0x2F` is a relay message, `0x30–0x3F` peer control. QUIC packets always
  set `0x40` or `0x80` (RFC 7983). [`classify`] returns the [`Datagram`] class.
- [`RelayEngine::handle`] takes one datagram, its source, a [`Now`] and a fresh [`Token`] from
  the driver's RNG, and returns an [`EngineOutput`]. [`RelayEngine::on_tick`] expires state.
- [`RelayClient`] is the registration FSM for one relay. On each deadline the driver calls
  [`RelayClient::poll_register`] (then [`RelayClient::register`]) and
  [`RelayClient::poll_keepalive`]. [`RelayClient::on_datagram`] yields a [`ClientEvent`].
- A client never stops registering, except on a relay id error ([`IdError`]; Relay rules 26
  and 28). Without a pin it learns the id from the first `COOKIE` (Relay rules 25–26).
- Timings: [`KEEPALIVE_INTERVAL`], [`REGISTER_RETRY`], [`SILENCE_LIMIT`], [`DEFAULT_TTL`].
- Link frames are peer control (`0x33`–`0x37`). [`LinkMsg::decode`] borrows a `DATA`'s sealed
  record from the datagram and refuses one shorter than [`DATA_MIN_LEN`]; [`SessionIndex`]
  keeps an index as its 4 wire bytes. Integers are big-endian; bytes after a fixed-size frame
  or a record are ignored. Sizes: [`INIT_LEN`], [`RESP_LEN`], [`COOKIE_REPLY_LEN`],
  [`UNKNOWN_INDEX_LEN`], [`AEAD_TAG_LEN`]; no reply frame is bigger than its request.

## Usage

```rust,no_run
use lattice_relay_proto::{Datagram, classify, decode};

fn on_datagram(bytes: &[u8]) {
    match classify(bytes) {
        Datagram::Relay => { let _msg = decode(bytes); }
        Datagram::Peer => { /* a peer ping: `PeerMsg::decode` */ }
        Datagram::Quic => { /* hand to quinn */ }
        Datagram::Unknown => { /* drop silently (rule 5) */ }
    }
}
```

A client's first `REGISTER` carries no cookie, so the relay answers `COOKIE`:

```rust
use lattice_key::{NodeKey, SecretKeyBytes};
use lattice_relay_proto::{
    ClientEvent, DEFAULT_TTL, EngineOutput, Now, RelayClient, RelayEngine, Token,
};
use std::time::Duration;

let relay_key = NodeKey::from_secret(SecretKeyBytes::new([1; 32]));
let node_key = NodeKey::from_secret(SecretKeyBytes::new([2; 32]));
let mut relay = RelayEngine::new(relay_key.node_id(), DEFAULT_TTL, [3; 32]);
let mut client = RelayClient::new(Some(relay_key.node_id()));

let mut out = Vec::new();
client.register(&node_key, [4; 16], 1_700_000_000, &mut out);
let now = Now::new(Duration::ZERO, 1_700_000_000);
let src = "192.0.2.7:5000".parse()?;
let EngineOutput::Reply(cookie) = relay.handle(now, src, &out, Token::from_bytes([5; 8])) else {
    panic!("expected a COOKIE");
};
assert_eq!(client.on_datagram(Duration::ZERO, cookie.bytes()), Some(ClientEvent::RegisterDue));
# Ok::<(), Box<dyn std::error::Error>>(())
```

## Errors

- [`CodecError`] never holds peer bytes; each variant has a stable [`CodecError::code`]
  (`relay.unknown_type`, `relay.truncated`, `relay.bad_node_id`).
- Bad, unknown or unauthorized datagrams are dropped silently: [`EngineOutput::Drop`] on the
  relay, `None` from [`RelayClient::on_datagram`].
- [`LinkMsg::decode`] and [`LinkRecord::decode`] return `None` for a bad frame or record; the
  link drops it silently.
