# lattice-sync-proto

Sync wire protocol between nodes: messages and their framing.

## Responsibilities

- Define every sync wire message ([`Message`]) and its framing ([`encode`], [`FrameDecoder`]).
- Define stream addressing and cursors: [`StreamId`], [`StreamKind`], [`Seq`], [`Have`].
- Define the pairing contract: the [`ConnectInfo`] (contact, [`PairId`], [`PairKey`]) and the [`PairMac`] of a pair request (D66).
- Define [`Contact`], the address `udp://<node id>@host:port` that reaches a node, with
  canonical hosts ([`Host`], [`HostPort`]; D54).

Owner specs: `docs/architecture/02-sync.md` › Wire messages; `docs/specs/core/01-connectivity.md` ›
Connect info, Contact.

Not responsible for:

- Folding changes into state, compaction, and stream kinds' `apply`. They belong to
  `lattice-sync` (L2 core, not yet created).
- I/O. The crate is sans-IO: callers push bytes read from a stream.

## Design

- Messages ride the control stream and per-stream channels of one QUIC connection
  (`docs/architecture/01-transport.md` › Channel layout).
- Payload encoding is postcard (D19). A frame is a big-endian `u32` length prefix plus a
  postcard body of at most [`MAX_FRAME_LEN`] bytes.
- [`Message`] variant order is the wire tag: append only. Retired tags decode as
  [`Decoded::Unsupported`], and [`encode`] refuses them.
- Unknown types decode to [`Decoded::Unsupported`] so the connection stays open
  (`docs/architecture/02-sync.md`, rule 5).
- [`FrameDecoder::with_max`] caps a pairing stream at [`PAIR_FRAME_MAX`].
- `Hello` carries [`PROTOCOL_VERSION`].

## Usage

```rust
use lattice_sync_proto::{Decoded, FrameDecoder, Message, encode};

let msg = Message::Unsubscribe { stream: "inst/1/state".parse()? };
let mut wire = Vec::new();
encode(&msg, &mut wire)?;
let mut dec = FrameDecoder::new();
// A frame split across reads decodes only once it is complete.
dec.push(&wire[..3]);
assert!(matches!(dec.next(), Ok(None)));
dec.push(&wire[3..]);
assert!(matches!(dec.next(), Ok(Some(Decoded::Message(m))) if m == msg));
assert!(matches!(dec.next(), Ok(None)));
# Ok::<(), Box<dyn std::error::Error>>(())
```

Connect info round-trips through [`ConnectInfo::encode`] and [`ConnectInfo::decode`]:

```rust
use lattice_key::{NodeKey, SecretKeyBytes};
use lattice_sync_proto::{ConnectInfo, Contact, HostPort, PairId, PairKey};

let worker = NodeKey::from_secret(SecretKeyBytes::new([1; 32])).node_id();
let at = HostPort::from_addr("192.0.2.1:4433".parse()?)?;
let info = ConnectInfo::new(Contact::new(worker, at), PairId::new([3; 16]), PairKey::new([2; 32]));
let code = info.encode();
assert_eq!(ConnectInfo::decode(&code)?, info);
# Ok::<(), Box<dyn std::error::Error>>(())
```

## Errors

- [`FrameError`] ends a channel: framing is lost (`sync.too_long`, `sync.malformed`).
- [`ConnectInfoError`] is `pair.invalid_code`.
- [`StreamIdError`], [`ContactError`], [`HostError`]: text that does not parse.
