//! Shared deterministic test fixtures: keys, handshakes and confirmed sessions.

use crate::control::NoiseControl;
use crate::entropy::Entropy;
use crate::hello::Hello;
use crate::session::ControlSession;
use lattice_identity::NodeKey;

/// BLAKE2s-256 digest of the seeded `INIT` frame of the transcript vector test. Updated
/// only with a deliberate wire change.
pub(crate) const INIT_DIGEST: &str =
    "8195cbd606e074b7787dbda21492a5929587054459e07547e17d70f8010c7e5b";

/// The node key of seed byte `seed` repeated.
pub(crate) fn key(seed: u8) -> NodeKey {
    NodeKey::from_seed([seed; 32])
}

/// Two confirmed sessions of one honest handshake between `a` and `b`, initiator first.
pub(crate) fn confirmed_pair(a: u8, b: u8) -> (ControlSession, ControlSession) {
    let (ka, kb) = (key(a), key(b));
    let mut noise = NoiseControl;
    let hello = Hello::new(ka.node_id(), 1, 1, 9);
    let (ihs, init_frame) = noise
        .start_initiator(&ka, hello, &kb.node_id(), Entropy::Seeded([a; 32]))
        .unwrap();
    let (rhs, _) = noise
        .read_init(&kb, &init_frame, Entropy::Seeded([b; 32]))
        .unwrap();
    let (session_b, resp_frame) = noise.write_response(rhs).unwrap();
    let session_a = noise.read_response(ihs, &resp_frame).unwrap();
    (session_a, session_b)
}
