//! The handshake messages on `snow` (16-link-handshake.md › Wire, rules 7–11): `INIT` and
//! `RESP` with their payload and macs. Every `HandshakeState` that fails is dropped, never
//! reused (RUSTSEC-2026-0626; 15-link.md › Crypto crate).

use crate::crypto::{Resolver, mac, mac_eq, mac1_key};
use crate::entropy::Draw;
use lattice_key::NodeId;
use lattice_relay_proto::{INIT_LEN, LinkInit, LinkMsg, LinkResp, RESP_LEN, SessionIndex};
use snow::{Builder, StatelessTransportState};

/// A handshake in flight: the initiator's, until its `RESP`; the responder's, until it writes
/// one. Never reused after an error.
pub use snow::HandshakeState;

/// The Noise protocol (rule 7).
const PARAMS: &str = "Noise_IK_25519_ChaChaPoly_BLAKE2s";
/// The Noise prologue (rule 7).
const PROLOGUE: &[u8] = b"lattice/1 link";
/// Payload: NodeId 32, boot id 8, `INIT` counter 4 (rule 7).
const HELLO_LEN: usize = 44;
/// Noise message 1: ephemeral 32, sealed static 48, sealed payload 60.
const MSG1_LEN: usize = 140;
/// Noise message 2: ephemeral 32, sealed empty payload 16.
const MSG2_LEN: usize = 48;
/// The two trailing macs of `INIT` and `RESP` (rule 9).
const MACS_LEN: usize = 32;
const MAC2_LEN: usize = 16;

/// The `INIT` payload: who the initiator says it is, and its replay guard (rules 7, 18).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hello {
    node: NodeId,
    boot: u64,
    counter: u32,
}

impl Hello {
    /// The payload of `node`'s `INIT` number `counter` in boot `boot`.
    pub fn new(node: NodeId, boot: u64, counter: u32) -> Self {
        Self {
            node,
            boot,
            counter,
        }
    }

    /// The initiator's NodeId (rule 7).
    pub fn node(&self) -> NodeId {
        self.node
    }

    /// Whether `self` is no newer than `stored` in the same boot: a replay (rule 18).
    pub fn replays(&self, stored: &Hello) -> bool {
        self.boot == stored.boot && self.counter <= stored.counter
    }

    fn encode(&self) -> [u8; HELLO_LEN] {
        let mut out = [0; HELLO_LEN];
        let (node, rest) = out.split_at_mut(32);
        let (boot, counter) = rest.split_at_mut(8);
        node.copy_from_slice(self.node.as_bytes());
        boot.copy_from_slice(&self.boot.to_be_bytes());
        counter.copy_from_slice(&self.counter.to_be_bytes());
        out
    }

    fn decode(bytes: &[u8]) -> Option<Self> {
        let (node, rest) = bytes.split_first_chunk::<32>()?;
        let (boot, rest) = rest.split_first_chunk::<8>()?;
        let (counter, _) = rest.split_first_chunk::<4>()?;
        Some(Self {
            node: NodeId::try_from_bytes(*node).ok()?,
            boot: u64::from_be_bytes(*boot),
            counter: u32::from_be_bytes(*counter),
        })
    }
}

fn builder(draw: Draw, secret: &[u8; 32]) -> Option<Builder<'_>> {
    let params = PARAMS.parse().ok()?;
    let builder = Builder::with_resolver(params, Box::new(Resolver::new(draw)));
    builder
        .local_private_key(secret)
        .ok()?
        .prologue(PROLOGUE)
        .ok()
}

/// The fields of an `INIT` before its macs.
pub struct InitParts {
    sender: SessionIndex,
    ephemeral: [u8; 32],
    sealed_static: [u8; 48],
    sealed_payload: [u8; 60],
}

impl InitParts {
    /// The Noise ephemeral; tagged `INIT`s are remembered by it (rule 14).
    pub fn ephemeral(&self) -> &[u8; 32] {
        &self.ephemeral
    }
}

/// Noise message 1 from `secret` to `responder` (rule 7); the macs come with
/// [`finish_init`].
pub fn start_init(
    draw: Draw,
    secret: &[u8; 32],
    responder: &[u8; 32],
    hello: &Hello,
    sender: SessionIndex,
) -> Option<(HandshakeState, InitParts)> {
    let mut hs = builder(draw, secret)?
        .remote_public_key(responder)
        .ok()?
        .build_initiator()
        .ok()?;
    let mut msg = [0; MSG1_LEN];
    if hs.write_message(&hello.encode(), &mut msg).ok()? != MSG1_LEN {
        return None;
    }
    let (ephemeral, rest) = msg.split_first_chunk::<32>()?;
    let (sealed_static, rest) = rest.split_first_chunk::<48>()?;
    let (sealed_payload, _) = rest.split_first_chunk::<60>()?;
    let parts = InitParts {
        sender,
        ephemeral: *ephemeral,
        sealed_static: *sealed_static,
        sealed_payload: *sealed_payload,
    };
    Some((hs, parts))
}

/// The `INIT` with its `tag`, `mac1` keyed by `responder` and `mac2` keyed by `cookie`
/// (rule 9).
pub fn finish_init(
    parts: &InitParts,
    tag: [u8; 8],
    responder: &[u8; 32],
    cookie: Option<&[u8; 16]>,
) -> LinkInit {
    let frame = |mac1, mac2| {
        let (s, e, st, p) = (
            parts.sender,
            parts.ephemeral,
            parts.sealed_static,
            parts.sealed_payload,
        );
        LinkInit::new(s, e, st, p, tag, mac1, mac2)
    };
    let mac1 = mac(
        &mac1_key(responder),
        &[&upto_mac1(&LinkMsg::Init(frame([0; 16], [0; 16])))],
    );
    let Some(cookie) = cookie else {
        return frame(mac1, [0; 16]);
    };
    let mac2 = mac(cookie, &[&upto_mac2(&LinkMsg::Init(frame(mac1, [0; 16])))]);
    frame(mac1, mac2)
}

/// The wire bytes up to `mac1`.
fn upto_mac1(msg: &LinkMsg<'_>) -> Vec<u8> {
    let mut out = Vec::with_capacity(INIT_LEN);
    msg.encode(&mut out);
    out.truncate(out.len().saturating_sub(MACS_LEN));
    out
}

/// The wire bytes up to `mac2`.
fn upto_mac2(msg: &LinkMsg<'_>) -> Vec<u8> {
    let mut out = Vec::with_capacity(INIT_LEN);
    msg.encode(&mut out);
    out.truncate(out.len().saturating_sub(MAC2_LEN));
    out
}

/// Rule 13: `mac1` of a message to us, keyed by our `mac1` key.
pub fn mac1_ok(msg: &LinkMsg<'_>, own_mac1_key: &[u8; 32], got: &[u8; 16]) -> bool {
    mac_eq(&mac(own_mac1_key, &[&upto_mac1(msg)]), got)
}

/// Rule 9: `mac2` under `cookie`.
pub fn mac2_ok(msg: &LinkMsg<'_>, cookie: &[u8; 16], got: &[u8; 16]) -> bool {
    mac_eq(&mac(cookie, &[&upto_mac2(msg)]), got)
}

/// Reads an `INIT` as the responder: the initiator's static key and its payload. `None`
/// for any Noise failure, an all-zero Diffie-Hellman included (rule 5).
pub fn read_init(
    draw: Draw,
    secret: &[u8; 32],
    init: &LinkInit,
) -> Option<(HandshakeState, [u8; 32], Hello)> {
    let mut hs = builder(draw, secret)?.build_responder().ok()?;
    let mut msg = Vec::with_capacity(MSG1_LEN);
    msg.extend_from_slice(init.ephemeral());
    msg.extend_from_slice(init.sealed_static());
    msg.extend_from_slice(init.sealed_payload());
    let mut payload = [0; HELLO_LEN];
    let n = hs.read_message(&msg, &mut payload).ok()?;
    let hello = Hello::decode(payload.get(..n)?)?;
    let remote = <[u8; 32]>::try_from(hs.get_remote_static()?).ok()?;
    Some((hs, remote, hello))
}

/// Writes the `RESP` to `init` and splits the session keys (rule 19). `mac1` is keyed by the
/// initiator's static key; `mac2` is always zero (rule 9).
pub fn write_resp(
    mut hs: HandshakeState,
    sender: SessionIndex,
    receiver: SessionIndex,
    initiator: &[u8; 32],
) -> Option<(StatelessTransportState, LinkResp)> {
    let mut msg = [0; MSG2_LEN];
    if hs.write_message(&[], &mut msg).ok()? != MSG2_LEN {
        return None;
    }
    let (ephemeral, sealed_empty) = msg.split_first_chunk::<32>()?;
    let sealed_empty = <[u8; 16]>::try_from(sealed_empty).ok()?;
    let frame = |mac1| LinkResp::new(sender, receiver, *ephemeral, sealed_empty, mac1, [0; 16]);
    let mut bytes = Vec::with_capacity(RESP_LEN);
    LinkMsg::Resp(frame([0; 16])).encode(&mut bytes);
    bytes.truncate(bytes.len().saturating_sub(MACS_LEN));
    let resp = frame(mac(&mac1_key(initiator), &[&bytes]));
    Some((hs.into_stateless_transport_mode().ok()?, resp))
}

/// Reads a `RESP` as the initiator and splits the session keys (rule 20).
pub fn read_resp(mut hs: HandshakeState, resp: &LinkResp) -> Option<StatelessTransportState> {
    let mut msg = Vec::with_capacity(MSG2_LEN);
    msg.extend_from_slice(resp.ephemeral());
    msg.extend_from_slice(resp.sealed_empty());
    hs.read_message(&msg, &mut []).ok()?;
    hs.into_stateless_transport_mode().ok()
}

#[cfg(test)]
mod tests;
