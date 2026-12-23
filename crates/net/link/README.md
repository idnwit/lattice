# `lattice-link-contract`

Datagram and peer-link contracts: the boundary that lets reliable transports compose over UDP, loopback or test links.

## Responsibilities

- Raw endpoint-keyed datagram I/O contract: `DatagramIo` with `Transmit`, `DatagramEvent`, `SendOutcome` and `LinkIoError`.
- Authenticated peer-keyed link contract: `PeerLink` with `LinkInput`, `LinkOutput` and `LinkError`.
- Pairing values: `PairingSecret`, `PeerName`, `PairingProof`.
- Shared identity, addressing and state types: `NodeId`, `Chain`, `PeerAddr`, `PeerState`, `PathKind`, `MAX_DATAGRAM`.

## Not responsible for

- No implementation: no sockets, no encryption, no handshakes, no retransmission.
- No runtime policy: no executor, no timers of its own, no threading.
- No reliable-stream semantics; those live in `lattice-reliable-contract`.

## Design

Two layers of contract, both sans-IO:

- `DatagramIo` is the raw nonblocking datagram plane, keyed by socket endpoint. It never blocks: sends report `SendOutcome::WouldBlock` under backpressure and `DatagramEvent::Writable` signals recovery.
- `PeerLink` sits above it, keyed by authenticated `NodeId`. The owner drives it as a state machine: inputs arrive through `handle(now, input)`, outputs are drained with `poll_output`, and `deadline` tells the owner when the next timer input is due. Time is always an explicit monotonic `Duration`, never read from a clock and never wall time.

Initiation is implicit — there is no open call and no dial completion output. Installing a pin (`pin`) or chains (`add_chains`) for a peer starts control-session initiation (CX-41); `unpin` and `remove_peer` tear it down. `pin`/`unpin` control trust: a control session is admissible only with an installed pin (CX-42). `add_chains` replaces the externally supplied chain set, deduplicated with `dedupe_chains` (CX-29); runtime-learned addr-exchange chains are internal state layered over it (CX-47). `remove_peer` drops the peer's chains and runtime state but keeps its pin.

Data flow: the owner feeds `LinkInput` (`IoReady`, `Timer`, `NetworkChanged`, `LocalAddrs`) into the engine; the engine emits `LinkOutput` — authenticated peer datagrams, `PeerState` transitions, and out-of-band errors. Upper layers observe peers only through `state` and `path`, both of which return no value for a peer with no installed runtime state (CX-48).

Pairing (`docs/specs/core/07-pairing-invite.md`) goes through the same plane. `LinkInput::Invite` opens or ends the one invite: an unpinned peer whose handshake proves it is pinned and reported as `LinkOutput::Paired`, and ending the invite unpins it again unless `pin` was called since. `LinkInput::PairWith` sets the secret and name sent in every handshake to one peer; the first answer is `LinkOutput::Proved`. `PairingSecret` and `PeerName` are the validated values, and the secret never appears in `Debug` output.

`send` is fire-and-forget UDP semantics and has no error return (CX-26): datagrams to an unknown, unpinned or chainless peer drop silently, and a payload larger than `MAX_DATAGRAM` drops silently (CX-49). `LinkError` therefore exists only for the operations that can fail — `pin` and `add_chains` — with `InvalidPeer` reporting a CX-44-invalid identity (non-canonical, small-order, or wrong-subgroup ed25519 key).

Invariants:

- `DatagramIo` implementations are nonblocking and owned by exactly one driver.
- `PeerLink: Send`; all time passes in as monotonic `Duration` arguments, so tests control the clock.
- `NodeId` wraps exactly 32 identity bytes and exposes canonical `AsRef<[u8]>`/`TryFrom<&[u8]>` conversions.
- No upper-layer observable ever contains an IP, port, or relay route (I-1).
- Every error variant exposes a stable machine-readable `code()` string; the strings are API.

Addressing follows the connectivity spec (CX-1, CX-2, CX-11, CX-29):

- `NodeId` canonical text form is exactly 64 lowercase hexadecimal characters — a one-to-one encoding of the 32 public-key bytes. `NodeId::from_hex` (and `FromStr`) reject wrong lengths, uppercase hex, and non-hex characters with distinct error codes. No cryptographic curve validation happens here; that belongs to the crypto implementation (CX-46).
- `Chain` is one chain of endpoint elements: a UDP endpoint plus an optional terminal relay marker. v1 knows exactly four forms — `/ip4/<ip>/udp/<port>` and `/ip6/<ip>/udp/<port>` (direct), each optionally terminated by `/relay` (relayed). No dns, no tcp, no other transports. A relayed chain is not a different kind of address; the endpoint element is the relay's own UDP endpoint and relay routing data never appears (CX-1).
- `PeerAddr` is the unified `peer_id@<chain>` form, one peer identity plus one chain. Formatting is canonical: lowercase hex, compressed lowercase IPv6, relay marker terminal.
- `dedupe_chains` implements CX-29 install-time deduplication by endpoint elements: first occurrence wins, order preserved, so chain priority is the caller's.
- `PeerAddrParseError::code()` flattens to the leaf element codes (`node_id.*`, `chain.*`), so one machine-readable code space covers all parse failures.

## Interface

| Need | Use |
|---|---|
| Raw datagram in/out | `DatagramIo` with `Transmit`, `DatagramEvent`, `SendOutcome` |
| Authenticated peer datagrams | `PeerLink` with `LinkInput`, `LinkOutput` |
| Trust and reachability | `pin`, `unpin`, `is_pinned`, `add_chains`, `remove_peer` |
| Peer identity, state, path, RTT | `NodeId`, `PeerState`, `PathKind`, `PeerLink::rtt` (CX-68) |
| Chain and peer-address text forms | `Chain`, `PeerAddr`, `dedupe_chains` |
| Failure classes | `LinkIoError`, `LinkError`, `NodeIdHexError`, `ChainParseError`, `PeerAddrParseError` (stable `code()` strings) |
| Payload budget | `MAX_DATAGRAM` |

Minimal mock implementations show the implementor-facing shape of both contracts.

### Addressing roundtrip

```rust
# use lattice_link_contract::{Chain, NodeId, PeerAddr, dedupe_chains};
# use std::net::SocketAddr;
let peer = NodeId::from_bytes([0xab; 32]);
let endpoint: SocketAddr = "192.0.2.1:9000".parse().expect("endpoint");

let direct = PeerAddr::new(peer, Chain::direct(endpoint));
let text = direct.to_text();
assert_eq!(
    text,
    format!("{}@/ip4/192.0.2.1/udp/9000", peer.to_hex()),
);
assert_eq!(text.parse::<PeerAddr>(), Ok(direct));

// Relayed chains share the unified form with a terminal relay marker.
let relayed = PeerAddr::new(peer, Chain::relayed(endpoint));
assert!(relayed.to_text().ends_with("/ip4/192.0.2.1/udp/9000/relay"));

// Install-time dedupe by endpoint elements: first occurrence wins.
let chains = dedupe_chains([Chain::direct(endpoint), Chain::direct(endpoint)]);
assert_eq!(chains, vec![Chain::direct(endpoint)]);

// Decoders reject non-canonical peer ids.
let uppercase = format!("{}@/ip4/192.0.2.1/udp/9000", peer.to_hex().to_uppercase());
assert!(uppercase.parse::<PeerAddr>().is_err());
```

### Mock raw datagram I/O

```rust
# use lattice_link_contract::{
#     DatagramEvent, DatagramIo, LinkIoError, SendOutcome, Transmit,
# };
# use std::collections::VecDeque;
# use std::net::SocketAddr;
struct MockIo {
    local: SocketAddr,
    inbox: VecDeque<DatagramEvent>,
    sent: Vec<Transmit>,
}

impl DatagramIo for MockIo {
    fn local_addr(&self) -> SocketAddr {
        self.local
    }

    fn try_recv(&mut self) -> Result<Option<DatagramEvent>, LinkIoError> {
        Ok(self.inbox.pop_front())
    }

    fn try_send(&mut self, transmit: &Transmit) -> Result<SendOutcome, LinkIoError> {
        self.sent.push(transmit.clone());
        Ok(SendOutcome::Sent)
    }
}

let endpoint: SocketAddr = "127.0.0.1:9000".parse().expect("endpoint");
let mut io = MockIo {
    local: endpoint,
    inbox: VecDeque::new(),
    sent: Vec::new(),
};
let outcome = io.try_send(&Transmit::new(endpoint, vec![1, 2, 3].into()));
assert_eq!(outcome, Ok(SendOutcome::Sent));
```

### Mock peer link

```rust
# use bytes::Bytes;
# use lattice_link_contract::{
#     Chain, LinkError, LinkInput, LinkOutput, NodeId, PathKind, PeerLink, PeerState,
# };
# use std::collections::{BTreeMap, VecDeque};
# use std::time::Duration;
struct MockPeerLink {
    local: NodeId,
    pinned: BTreeMap<NodeId, Vec<Chain>>,
    outputs: VecDeque<LinkOutput>,
}

impl PeerLink for MockPeerLink {
    fn local_id(&self) -> NodeId {
        self.local
    }

    fn pin(&mut self, _now: Duration, peer: NodeId) -> Result<(), LinkError> {
        self.pinned.entry(peer).or_default();
        self.outputs.push_back(LinkOutput::Status {
            peer,
            state: PeerState::Connecting,
        });
        Ok(())
    }

    fn unpin(&mut self, _now: Duration, peer: NodeId) {
        self.pinned.remove(&peer);
        self.outputs.push_back(LinkOutput::Status {
            peer,
            state: PeerState::Lost,
        });
    }

    fn is_pinned(&self, peer: NodeId) -> bool {
        self.pinned.contains_key(&peer)
    }

    fn add_chains(
        &mut self,
        _now: Duration,
        peer: NodeId,
        chains: &[Chain],
    ) -> Result<(), LinkError> {
        self.pinned.insert(peer, chains.to_vec());
        Ok(())
    }

    fn remove_peer(&mut self, _now: Duration, peer: NodeId) {
        self.pinned.remove(&peer);
    }

    fn send(&mut self, _now: Duration, peer: NodeId, bytes: &[u8]) {
        // Fire-and-forget: unknown or chainless peers drop silently.
        if self.pinned.get(&peer).is_some_and(|chains| !chains.is_empty()) {
            self.outputs.push_back(LinkOutput::Datagram {
                peer,
                bytes: Bytes::copy_from_slice(bytes),
            });
        }
    }

    fn path(&self, peer: NodeId) -> Option<PathKind> {
        let chain = self.pinned.get(&peer)?.first()?;
        Some(if chain.is_relayed() {
            PathKind::Relayed
        } else {
            PathKind::Direct
        })
    }

    fn state(&self, peer: NodeId) -> Option<PeerState> {
        self.pinned.contains_key(&peer).then_some(PeerState::Connecting)
    }

    fn rtt(&self, _peer: NodeId) -> Option<Duration> {
        None
    }

    fn handle(&mut self, _now: Duration, input: LinkInput) {
        match input {
            LinkInput::IoReady | LinkInput::Timer | LinkInput::NetworkChanged => {}
            LinkInput::LocalAddrs(_) => {}
            // Pairing; a mock ignores it.
            LinkInput::Invite(_) | LinkInput::PairWith { .. } => {}
        }
    }

    fn poll_output(&mut self) -> Option<LinkOutput> {
        self.outputs.pop_front()
    }

    fn deadline(&self) -> Option<Duration> {
        None
    }
}

let mut link = MockPeerLink {
    local: NodeId::from_bytes([1; 32]),
    pinned: BTreeMap::new(),
    outputs: VecDeque::new(),
};
let peer = NodeId::from_bytes([2; 32]);
link.pin(Duration::ZERO, peer).expect("mock pin");
assert!(matches!(
    link.poll_output(),
    Some(LinkOutput::Status {
        state: PeerState::Connecting,
        ..
    })
));
assert_eq!(link.state(peer), Some(PeerState::Connecting));
```

Consumers compose generically over the traits, so tests can substitute loopback or fake links.

## Current limitations

- No wire types: framing and encryption formats are defined by implementations, not here.
