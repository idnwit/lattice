# `lattice-link-contract`

Datagram and peer-link contracts: the boundary that lets reliable transports compose over UDP, loopback or test links.

## Responsibilities

- Raw endpoint-keyed datagram I/O contract: `DatagramIo` with `Transmit`, `DatagramEvent`, `SendOutcome` and `LinkIoError`.
- Authenticated peer-keyed link contract: `PeerLink` with `LinkInput`, `LinkOutput` and `LinkError`.
- Shared identity and addressing types: `NodeId`, `Contact`, `CallId`, `LinkStatus`.

## Not responsible for

- No implementation: no sockets, no encryption, no handshakes, no retransmission.
- No runtime policy: no executor, no timers of its own, no threading.
- No reliable-stream semantics; those live in `lattice-reliable-contract`.

## Design

Two layers of contract, both sans-IO:

- `DatagramIo` is the raw nonblocking datagram plane, keyed by socket endpoint. It never blocks: sends report `SendOutcome::WouldBlock` under backpressure and `DatagramEvent::Writable` signals recovery.
- `PeerLink` sits above it, keyed by authenticated `NodeId`. The owner drives it as a state machine: inputs arrive through `handle(now, wall_ms, input)`, outputs are drained with `poll_output`, and `deadline` tells the owner when the next timer input is due. Time is always an explicit parameter, never read from a clock.

Data flow: the owner feeds `LinkInput` (`IoReady`, `Timer`, `NetworkChanged`, `LocalAddrs`) into the engine; the engine emits `LinkOutput` — authenticated peer datagrams, `LinkStatus` health transitions, dial completions keyed by `CallId`, and out-of-band errors.

Invariants:

- `DatagramIo` implementations are nonblocking and owned by exactly one driver.
- `PeerLink: Send`; all time passes in as arguments, so tests control the clock.
- `NodeId` wraps exactly 32 identity bytes and exposes canonical `AsRef<[u8]>`/`TryFrom<&[u8]>` conversions; `Contact` describes only initial reachability.
- Every error variant exposes a stable machine-readable `code()` string; the strings are API.

## Interface

| Need | Use |
|---|---|
| Raw datagram in/out | `DatagramIo` with `Transmit`, `DatagramEvent`, `SendOutcome` |
| Authenticated peer datagrams | `PeerLink` with `LinkInput`, `LinkOutput` |
| Peer identity, reachability, health | `NodeId`, `Contact`, `CallId`, `LinkStatus` |
| Failure classes | `LinkIoError`, `LinkError` (stable `code()` strings) |

Minimal mock implementations show the implementor-facing shape of both contracts.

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
#     CallId, Contact, LinkError, LinkInput, LinkOutput, LinkStatus, NodeId, PeerLink,
# };
# use std::collections::VecDeque;
# use std::time::Duration;
struct MockPeerLink {
    local: NodeId,
    outputs: VecDeque<LinkOutput>,
    next_call: u64,
}

impl PeerLink for MockPeerLink {
    fn local_id(&self) -> NodeId {
        self.local
    }

    fn handle(&mut self, _now: Duration, _wall_ms: u64, input: LinkInput) {
        match input {
            LinkInput::IoReady | LinkInput::Timer | LinkInput::NetworkChanged => {}
            LinkInput::LocalAddrs(_) => {}
        }
    }

    fn poll_output(&mut self) -> Option<LinkOutput> {
        self.outputs.pop_front()
    }

    fn open(
        &mut self,
        _now: Duration,
        _wall_ms: u64,
        peer: NodeId,
        _contact: Contact,
    ) -> Result<CallId, LinkError> {
        let call = CallId::new(self.next_call);
        self.next_call = self.next_call.wrapping_add(1);
        self.outputs.push_back(LinkOutput::Dial {
            call,
            peer,
            result: Ok(()),
        });
        self.outputs.push_back(LinkOutput::Status {
            peer,
            status: LinkStatus::Connecting,
        });
        Ok(call)
    }

    fn send(
        &mut self,
        _now: Duration,
        _wall_ms: u64,
        peer: NodeId,
        bytes: &[u8],
    ) -> Result<(), LinkError> {
        self.outputs.push_back(LinkOutput::Datagram {
            peer,
            bytes: Bytes::copy_from_slice(bytes),
        });
        Ok(())
    }

    fn deadline(&self) -> Option<Duration> {
        None
    }
}

let mut link = MockPeerLink {
    local: NodeId::from_bytes([1; 32]),
    outputs: VecDeque::new(),
    next_call: 1,
};
let peer = NodeId::from_bytes([2; 32]);
let call = link
    .open(Duration::ZERO, 0, peer, Contact::Auto)
    .expect("mock open");
assert_eq!(call.get(), 1);
assert!(matches!(
    link.poll_output(),
    Some(LinkOutput::Dial { .. })
));
```

Consumers compose generically over the traits, so tests can substitute loopback or fake links.

## Current limitations

- Greenfield skeleton: `LinkError::Unimplemented` marks parts not implemented yet.
- No wire types: framing and encryption formats are defined by implementations, not here.
