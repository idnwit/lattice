//! Peer control: `PEER_PING` and `PEER_PONG` between two nodes, outside QUIC
//! (13-path-control.md › Wire; D58). Raw on a direct path, the payload of `SEND`/`RECV` on
//! a relay path. The relay never reads them.

/// Bytes of either message: type 1 + `t` 8. Equal sizes: a `PEER_PONG` cannot amplify.
const LEN: usize = 9;

/// One peer control message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PeerMsg {
    /// `[0x30][t 8]`: `t` is the sender's random base plus its clock in µs.
    Ping(u64),
    /// `[0x31][t 8]`: echoes the `t` of a `PEER_PING`.
    Pong(u64),
}

impl PeerMsg {
    /// The wire form.
    pub fn encode(self) -> [u8; LEN] {
        let (kind, t) = match self {
            Self::Ping(t) => (0x30, t),
            Self::Pong(t) => (0x31, t),
        };
        let mut out = [kind; LEN];
        let (_, tail) = out.split_at_mut(1);
        tail.copy_from_slice(&t.to_be_bytes());
        out
    }

    /// Decodes one message; `None` for any other type or length. Never panics.
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        let (&kind, t) = bytes.split_first()?;
        let t = u64::from_be_bytes(t.try_into().ok()?);
        match kind {
            0x30 => Some(Self::Ping(t)),
            0x31 => Some(Self::Pong(t)),
            _ => None,
        }
    }
}
