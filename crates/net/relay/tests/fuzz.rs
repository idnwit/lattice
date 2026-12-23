//! I-RL-3 and codec properties over arbitrary input.

#![expect(
    clippy::unwrap_used,
    reason = "test failures are explicit harness failures"
)]

use bytes::Bytes;
use lattice_relay_proto::{
    RelayFrame, RelayServerConfig, RelayServerEngine, VerifyDecision, worker_tag,
};
use proptest::prelude::*;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::time::Duration;

type Frame = RelayFrame<[u8; 32]>;
type Engine = RelayServerEngine<
    [u8; 32],
    fn(&[u8; 32], &[u8; 32], &[u8; 64]) -> VerifyDecision,
    fn(&[u8]) -> [u8; 32],
>;

fn accept(_: &[u8; 32], _: &[u8; 32], _: &[u8; 64]) -> VerifyDecision {
    VerifyDecision::Accept
}

/// Test-only MAC: folds the input, so nonces differ per address and epoch.
fn mac(data: &[u8]) -> [u8; 32] {
    let mut out = [0_u8; 32];
    for (index, byte) in data.iter().enumerate() {
        out[index % 32] = out[index % 32].wrapping_mul(31).wrapping_add(*byte);
    }
    out
}

fn address(index: u8, v6: bool) -> SocketAddr {
    let ip = if v6 {
        IpAddr::V6(Ipv6Addr::LOCALHOST)
    } else {
        IpAddr::V4(Ipv4Addr::LOCALHOST)
    };
    SocketAddr::new(ip, 1_000 + u16::from(index))
}

fn engine() -> Engine {
    RelayServerEngine::new(RelayServerConfig::default(), accept as _, mac as _)
}

/// The nonce the relay hands `source` at `now`.
fn nonce_of(engine: &mut Engine, source: SocketAddr, now: Duration) -> [u8; 32] {
    let frame = Frame::Register {
        peer: [0; 32],
        nonce: [0; 32],
        signature: [0; 64],
    };
    let out = engine.handle_at(source, frame, now);
    let reply = Frame::decode(out.transmit().unwrap().bytes()).unwrap();
    let RelayFrame::Challenge { nonce, .. } = reply else {
        return [0; 32];
    };
    nonce
}

#[derive(Debug, Clone)]
enum Step {
    Register(u8, u8),
    ByWorker(u8, u8, Vec<u8>),
    ByClient(u8, u8, Vec<u8>),
    Raw(u8, Vec<u8>),
}

fn step() -> impl Strategy<Value = Step> {
    let payload = proptest::collection::vec(any::<u8>(), 0..64);
    prop_oneof![
        (0..4u8, 0..6u8).prop_map(|(peer, from)| Step::Register(peer, from)),
        (0..6u8, 0..4u8, payload.clone()).prop_map(|(from, to, p)| Step::ByWorker(from, to, p)),
        (0..6u8, 0..6u8, payload).prop_map(|(from, to, p)| Step::ByClient(from, to, p)),
        (0..6u8, proptest::collection::vec(any::<u8>(), 0..200))
            .prop_map(|(from, bytes)| Step::Raw(from, bytes)),
    ]
}

fn apply(engine: &mut Engine, step: &Step, v6: bool, now: Duration) {
    let (source, frame) = match step {
        Step::Register(peer, from) => {
            let source = address(*from, v6);
            let nonce = nonce_of(engine, source, now);
            let frame = Frame::Register {
                peer: [*peer; 32],
                nonce,
                signature: [0; 64],
            };
            (source, frame)
        }
        Step::ByWorker(from, to, payload) => (
            address(*from, v6),
            Frame::ByWorker {
                tag: worker_tag(&[*to; 32]),
                payload: Bytes::copy_from_slice(payload),
            },
        ),
        Step::ByClient(from, to, payload) => (
            address(*from, v6),
            Frame::ByClient {
                client: address(*to, v6),
                payload: Bytes::copy_from_slice(payload),
            },
        ),
        Step::Raw(from, bytes) => {
            let Ok(frame) = Frame::decode(bytes) else {
                return;
            };
            (address(*from, v6), frame)
        }
    };
    let length = frame.encode().len();
    let out = engine.handle_at(source, frame, now);
    if let Some(reply) = out.transmit()
        && reply.to() == source
    {
        assert!(reply.bytes().len() <= length, "I-RL-3 reply to source");
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn decode_never_panics(bytes in proptest::collection::vec(any::<u8>(), 0..300)) {
        if let Ok(frame) = Frame::decode(&bytes) {
            let encoded = frame.encode();
            prop_assert_eq!(encoded.as_ref(), bytes.as_slice());
        }
    }

    #[test]
    fn no_datagram_grows_a_reply_or_breaks_the_engine(
        steps in proptest::collection::vec((step(), 0..20_000u64), 0..80),
        v6 in any::<bool>(),
    ) {
        let mut engine = engine();
        let mut now = Duration::ZERO;
        for (step, advance) in &steps {
            now += Duration::from_millis(*advance);
            apply(&mut engine, step, v6, now);
        }
        engine.expire(now + Duration::from_secs(3_600));
        prop_assert_eq!(engine.registration_count(), 0);
        prop_assert_eq!(engine.next_deadline(), None);
    }
}
