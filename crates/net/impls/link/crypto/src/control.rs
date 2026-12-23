use crate::NoiseError;
use crate::entropy::{Draw, Entropy};
use crate::hello::{Hello, MAX_HELLO_LEN, is_hello_len};
use crate::resolver::Resolver;
use crate::session::ControlSession;
use lattice_identity::{NodeKey, x25519_public};
use lattice_link_contract::NodeId;
use snow::Builder;
use subtle::ConstantTimeEq as _;

/// The Noise protocol (CX-31).
const PARAMS: &str = "Noise_IK_25519_ChaChaPoly_BLAKE2s";
/// The Noise prologue: the simple greenfield control profile, not the legacy wire.
const PROLOGUE: &[u8] = b"lattice/1 control";
/// Noise message 1 without the sealed hello: ephemeral 32, sealed static 48,
/// payload tag 16.
const INIT_OVERHEAD: usize = 96;

/// Whether `len` is the length of a Noise message 1: a hello without or with
/// the pairing block (CX-53).
#[must_use]
pub const fn is_init_len(len: usize) -> bool {
    len >= INIT_OVERHEAD && is_hello_len(len - INIT_OVERHEAD)
}
/// Noise message 2: ephemeral 32, sealed empty payload 16.
pub(crate) const RESP_LEN: usize = 48;

/// Initiator-side handshake state. Never reusable after an error (CX-45).
#[derive(Debug)]
pub struct InitiatorHandshake {
    state: snow::HandshakeState,
    session_index: u32,
}

/// Responder-side handshake state, with the initiator identity already authenticated and
/// validated. Never reusable after an error (CX-45).
///
/// The caller inspects the returned [`Hello`] against its pinned peers *before* accepting
/// the session with [`NoiseControl::write_response`] (CX-42): dropping the handshake is
/// the rejection.
#[derive(Debug)]
pub struct ResponderHandshake {
    state: snow::HandshakeState,
    session_index: u32,
}

impl ResponderHandshake {
    /// The nonzero session index the initiator proposed, which this session adopts
    /// if the caller accepts the handshake (CX-53). Exposed before acceptance so the
    /// engine can already key its routing decision on it.
    #[must_use]
    pub const fn session_index(&self) -> u32 {
        self.session_index
    }
}

/// Noise control-session state machine factory and codec boundary.
///
/// Stateless itself: every handshake or session state is in the typed values it returns.
#[derive(Debug, Default)]
pub struct NoiseControl;

fn builder<'a>(entropy: Entropy, secret: &'a [u8; 32]) -> Result<Builder<'a>, NoiseError> {
    let params = PARAMS.parse().map_err(|_| NoiseError::HandshakeFailed)?;
    Builder::with_resolver(params, Box::new(Resolver::new(Draw::new(entropy))))
        .local_private_key(secret)
        .map_err(|_| NoiseError::HandshakeFailed)?
        .prologue(PROLOGUE)
        .map_err(|_| NoiseError::HandshakeFailed)
}

impl NoiseControl {
    /// Starts an initiator handshake to the pinned responder identity (CX-42: the caller
    /// supplies the expected peer's node id, never a value learned from the wire).
    ///
    /// The identity→static conversion is applied internally: `responder` must be a valid
    /// connectivity identity (CX-44), and its X25519 image is the static key the Noise
    /// handshake pins.
    ///
    /// # Errors
    ///
    /// [`NoiseError::InvalidIdentity`] when `responder` is not a valid connectivity
    /// identity, before anything is encoded or sent; [`NoiseError::HandshakeFailed`]
    /// on any Noise or entropy failure (CX-45).
    pub fn start_initiator(
        &mut self,
        key: &NodeKey,
        hello: Hello,
        responder: &NodeId,
        entropy: Entropy,
    ) -> Result<(InitiatorHandshake, Vec<u8>), NoiseError> {
        let responder_static = x25519_public(responder)?;
        let mut state = builder(entropy, key.x25519_secret().as_bytes())?
            .remote_public_key(&responder_static)
            .map_err(|_| NoiseError::HandshakeFailed)?
            .build_initiator()
            .map_err(|_| NoiseError::HandshakeFailed)?;
        let payload = hello.encode();
        let mut frame = vec![0; INIT_OVERHEAD + payload.len()];
        let n = state
            .write_message(&payload, &mut frame)
            .map_err(|_| NoiseError::HandshakeFailed)?;
        frame.truncate(n);
        let handshake = InitiatorHandshake {
            state,
            session_index: hello.session_index(),
        };
        Ok((handshake, frame))
    }

    /// Reads an initiator handshake as the responder.
    ///
    /// On success the initiator's claimed node id is already bound to its Noise static
    /// key (CX-32, CX-44): a hello whose node has no canonical, torsion-free image, or
    /// whose image is not the static key, is [`NoiseError::InvalidIdentity`]. The caller
    /// then decides pinning (CX-42) before [`NoiseControl::write_response`].
    ///
    /// # Errors
    ///
    /// [`NoiseError::Malformed`] for a wrong-shape frame or a zero session index
    /// (CX-53: the index is nonzero by contract, so zero is malformed wire data, not
    /// an identity or authentication failure); [`NoiseError::HandshakeFailed`]
    /// for authentication failures, replays of ciphertext included;
    /// [`NoiseError::InvalidIdentity`] for the identity binding above.
    pub fn read_init(
        &mut self,
        key: &NodeKey,
        frame: &[u8],
        entropy: Entropy,
    ) -> Result<(ResponderHandshake, Hello), NoiseError> {
        if !is_init_len(frame.len()) {
            return Err(NoiseError::Malformed);
        }
        let mut state = builder(entropy, key.x25519_secret().as_bytes())?
            .build_responder()
            .map_err(|_| NoiseError::HandshakeFailed)?;
        let mut payload = [0; MAX_HELLO_LEN];
        let n = state
            .read_message(frame, &mut payload)
            .map_err(|_| NoiseError::HandshakeFailed)?;
        let hello = Hello::decode(payload.get(..n).ok_or(NoiseError::Malformed)?)
            .ok_or(NoiseError::Malformed)?;
        let remote: [u8; 32] = state
            .get_remote_static()
            .and_then(|s| s.first_chunk::<32>().copied())
            .ok_or(NoiseError::HandshakeFailed)?;
        // CX-32/CX-44: the claimed node id must be a valid connectivity identity whose
        // X25519 image is exactly the static key the handshake authenticated.
        let image = x25519_public(&hello.node())?;
        if !bool::from(image.ct_eq(&remote)) {
            return Err(NoiseError::InvalidIdentity);
        }
        let handshake = ResponderHandshake {
            state,
            session_index: hello.session_index(),
        };
        Ok((handshake, hello))
    }

    /// Writes the responder handshake, confirming the session on this side.
    ///
    /// # Errors
    ///
    /// [`NoiseError::HandshakeFailed`] on any Noise failure; the handshake state is
    /// consumed either way (CX-45).
    pub fn write_response(
        &mut self,
        handshake: ResponderHandshake,
    ) -> Result<(ControlSession, Vec<u8>), NoiseError> {
        let mut state = handshake.state;
        let mut frame = vec![0; RESP_LEN];
        let n = state
            .write_message(&[], &mut frame)
            .map_err(|_| NoiseError::HandshakeFailed)?;
        frame.truncate(n);
        let transport = state
            .into_stateless_transport_mode()
            .map_err(|_| NoiseError::HandshakeFailed)?;
        Ok((
            ControlSession::new(transport, handshake.session_index),
            frame,
        ))
    }

    /// Reads the responder handshake as the initiator, confirming the session.
    ///
    /// # Errors
    ///
    /// [`NoiseError::Malformed`] for a wrong-shape frame; [`NoiseError::HandshakeFailed`]
    /// for authentication failures. The handshake state is consumed either way (CX-45).
    pub fn read_response(
        &mut self,
        handshake: InitiatorHandshake,
        frame: &[u8],
    ) -> Result<ControlSession, NoiseError> {
        if frame.len() != RESP_LEN {
            return Err(NoiseError::Malformed);
        }
        let mut state = handshake.state;
        state
            .read_message(frame, &mut [])
            .map_err(|_| NoiseError::HandshakeFailed)?;
        let transport = state
            .into_stateless_transport_mode()
            .map_err(|_| NoiseError::HandshakeFailed)?;
        Ok(ControlSession::new(transport, handshake.session_index))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hello::HELLO_LEN;
    use crate::hello::allocate_session_index;
    use crate::testkit;
    use blake2::digest::Digest as _;
    use lattice_link_contract::NodeId;

    #[test]
    fn ik_handshake_roundtrips() {
        let (init, resp) = (testkit::key(1), testkit::key(2));
        let mut noise = NoiseControl;
        let hello = Hello::new(init.node_id(), 7, 1, 9);
        let (ihs, init_frame) = noise
            .start_initiator(&init, hello, &resp.node_id(), Entropy::Seeded([1; 32]))
            .unwrap();
        assert_eq!(init_frame.len(), INIT_OVERHEAD + HELLO_LEN, "case=init len");
        let (rhs, got) = noise
            .read_init(&resp, &init_frame, Entropy::Seeded([2; 32]))
            .unwrap();
        assert_eq!(got, hello, "case=hello");
        let (_session_r, resp_frame) = noise.write_response(rhs).unwrap();
        assert_eq!(resp_frame.len(), RESP_LEN, "case=resp len");
        let _session_i = noise.read_response(ihs, &resp_frame).unwrap();
    }

    /// CX-53: both sides adopt the initiator's session index. The responder can read
    /// it off the handshake before accepting; both confirmed sessions carry it.
    #[test]
    fn both_sides_adopt_the_initiators_session_index() {
        let (init, resp) = (testkit::key(1), testkit::key(2));
        let mut noise = NoiseControl;
        let index = allocate_session_index(123_456, 0);
        let hello = Hello::new(init.node_id(), 7, 1, index);
        let (ihs, init_frame) = noise
            .start_initiator(&init, hello, &resp.node_id(), Entropy::Seeded([1; 32]))
            .unwrap();
        let (rhs, got) = noise
            .read_init(&resp, &init_frame, Entropy::Seeded([2; 32]))
            .unwrap();
        assert_eq!(got.session_index(), index, "case=hello index");
        assert_eq!(rhs.session_index(), index, "case=responder pre-accept");
        let (session_r, resp_frame) = noise.write_response(rhs).unwrap();
        let session_i = noise.read_response(ihs, &resp_frame).unwrap();
        assert_eq!(session_r.session_index(), index, "case=responder session");
        assert_eq!(session_i.session_index(), index, "case=initiator session");
    }

    /// CX-53: a hello carrying a zero session index is malformed wire data, so the
    /// responder rejects it before any identity validation or session state.
    #[test]
    fn a_zero_session_index_is_malformed() {
        let (init, resp) = (testkit::key(1), testkit::key(2));
        let mut noise = NoiseControl;
        let hello = Hello::new(init.node_id(), 7, 1, 0);
        let (_ihs, init_frame) = noise
            .start_initiator(&init, hello, &resp.node_id(), Entropy::Seeded([1; 32]))
            .unwrap();
        assert_eq!(
            noise
                .read_init(&resp, &init_frame, Entropy::Seeded([2; 32]))
                .map(|_| ()),
            Err(NoiseError::Malformed),
            "case=zero index"
        );
    }

    #[test]
    fn tampered_frames_open_no_handshake() {
        let (init, resp) = (testkit::key(1), testkit::key(2));
        let mut noise = NoiseControl;
        let hello = Hello::new(init.node_id(), 7, 1, 9);
        let (_ihs, init_frame) = noise
            .start_initiator(&init, hello, &resp.node_id(), Entropy::Seeded([1; 32]))
            .unwrap();
        let mut tampered = init_frame.clone();
        if let Some(last) = tampered.last_mut() {
            *last ^= 1;
        }
        assert_eq!(
            noise
                .read_init(&resp, &tampered, Entropy::Seeded([2; 32]))
                .map(|_| ()),
            Err(NoiseError::HandshakeFailed),
            "case=tampered"
        );
        assert_eq!(
            noise
                .read_init(&resp, &init_frame[..60], Entropy::Seeded([2; 32]))
                .map(|_| ()),
            Err(NoiseError::Malformed),
            "case=truncated"
        );
    }

    /// CX-32: the hello's node id must be the ed25519 key behind the Noise static key.
    #[test]
    fn an_identity_mismatch_is_rejected() {
        let (init, other, resp) = (testkit::key(1), testkit::key(3), testkit::key(2));
        let mut noise = NoiseControl;
        // The initiator signs in as `other` but proves possession of `init`'s key.
        let hello = Hello::new(other.node_id(), 7, 1, 9);
        let (_ihs, init_frame) = noise
            .start_initiator(&init, hello, &resp.node_id(), Entropy::Seeded([1; 32]))
            .unwrap();
        assert_eq!(
            noise
                .read_init(&resp, &init_frame, Entropy::Seeded([2; 32]))
                .map(|_| ()),
            Err(NoiseError::InvalidIdentity),
            "case=mismatch"
        );
    }

    /// CX-44: an invalid responder node id fails before any handshake bytes exist.
    #[test]
    fn an_invalid_responder_identity_fails_before_the_handshake() {
        let init = testkit::key(1);
        let mut noise = NoiseControl;
        let hello = Hello::new(init.node_id(), 7, 1, 9);
        // The small-order identity point: parseable as ed25519, invalid under CX-44.
        let mut small_order = [0u8; 32];
        small_order[0] = 1;
        let weak = NodeId::from_bytes(small_order);
        assert_eq!(
            noise
                .start_initiator(&init, hello, &weak, Entropy::Seeded([1; 32]))
                .map(|_| ()),
            Err(NoiseError::InvalidIdentity),
            "case=invalid responder id"
        );
    }

    /// CX-42: the responder inspects the validated identity before accepting; a peer that
    /// is not pinned is dropped by dropping the handshake, never by writing a response.
    #[test]
    fn unpinned_peers_are_dropped_before_session_state() {
        let (init, resp) = (testkit::key(1), testkit::key(2));
        let mut noise = NoiseControl;
        let hello = Hello::new(init.node_id(), 7, 1, 9);
        let (_ihs, init_frame) = noise
            .start_initiator(&init, hello, &resp.node_id(), Entropy::Seeded([1; 32]))
            .unwrap();
        let (rhs, hello) = noise
            .read_init(&resp, &init_frame, Entropy::Seeded([2; 32]))
            .unwrap();
        // The pinning hook: the caller compares the validated hello node id against
        // its pins — the identity is already bound to the authenticated static key.
        assert_ne!(hello.node(), testkit::key(9).node_id(), "case=not pinned");
        assert_eq!(hello.node(), init.node_id(), "case=pinned");
        drop(rhs);
    }

    #[test]
    fn invalid_node_ids_never_complete_a_handshake() {
        // A hello claiming the ed25519 identity point (small order) is rejected even
        // though the Noise layer itself authenticated.
        let (init, resp) = (testkit::key(1), testkit::key(2));
        let mut noise = NoiseControl;
        let mut small_order = [0u8; 32];
        small_order[0] = 1;
        let hello = Hello::new(NodeId::from_bytes(small_order), 7, 1, 9);
        let (_ihs, init_frame) = noise
            .start_initiator(&init, hello, &resp.node_id(), Entropy::Seeded([1; 32]))
            .unwrap();
        assert_eq!(
            noise
                .read_init(&resp, &init_frame, Entropy::Seeded([2; 32]))
                .map(|_| ()),
            Err(NoiseError::InvalidIdentity),
            "case=small order identity"
        );
    }

    #[test]
    fn a_pairing_init_has_a_valid_length_and_hides_its_block() {
        let (init, resp) = (testkit::key(1), testkit::key(2));
        let mut noise = NoiseControl;
        let proof = lattice_link_contract::PairingProof {
            secret: lattice_link_contract::PairingSecret::from_bytes([0x5a; 16]),
            name: lattice_link_contract::PeerName::new("work-laptop").unwrap(),
        };
        let hello = Hello::new(init.node_id(), 7, 1, 9).with_pairing(Some(proof));
        let (_ihs, frame) = noise
            .start_initiator(&init, hello, &resp.node_id(), Entropy::Seeded([1; 32]))
            .unwrap();
        assert!(is_init_len(frame.len()), "case=len {}", frame.len());
        assert!(!frame.windows(16).any(|w| w == [0x5a; 16]), "case=secret");
        assert!(!frame.windows(11).any(|w| w == b"work-laptop"), "case=name");
        let (_rhs, got) = noise
            .read_init(&resp, &frame, Entropy::Seeded([2; 32]))
            .unwrap();
        assert_eq!(got.pairing(), Some(proof), "case=carried");
        for len in [0, 95, 143, 145, 160, frame.len() + 100] {
            assert!(!is_init_len(len), "case={len}");
        }
    }

    /// Deterministic vector: seeded entropy fixes the whole transcript. Guards against
    /// accidental framing or prologue changes; update only with a spec change.
    #[test]
    fn the_transcript_is_deterministic_for_seeded_entropy() {
        let (init, resp) = (testkit::key(1), testkit::key(2));
        let mut noise = NoiseControl;
        let hello = Hello::new(init.node_id(), 7, 1, 9);
        let (_ihs, frame) = noise
            .start_initiator(&init, hello, &resp.node_id(), Entropy::Seeded([42; 32]))
            .unwrap();
        let digest = blake2::Blake2s256::digest(&frame);
        assert_eq!(
            hex(&digest),
            testkit::INIT_DIGEST,
            "case=init digest; frame={}",
            hex(&frame)
        );
    }

    fn hex(bytes: &[u8]) -> String {
        let mut out = String::new();
        for b in bytes {
            out.push_str(&format!("{b:02x}"));
        }
        out
    }
}
