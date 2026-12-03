//! Session records: the one inner message a `DATA` seals, `[kind 1][body]`
//! (16-link-handshake.md, rule 12; D64). `lattice-link` seals and opens them.

use crate::candidates::Candidates;

/// The kind bytes (16-link-handshake.md › Wire, inner kinds).
const CONFIRM: u8 = 0x01;
const PING: u8 = 0x02;
const PONG: u8 = 0x03;
const CANDIDATES: u8 = 0x04;
const CANDIDATES_ACK: u8 = 0x05;

/// One inner message of a `DATA`. Integers are big-endian (13-path-control.md, rules 27 and
/// 30). Bytes after the body are ignored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkRecord {
    /// `[0x01]`: key confirmation (rule 20).
    Confirm,
    /// `[0x02][t 8]`: a peer ping (D58), from D64 step 6.
    Ping(u64),
    /// `[0x03][t 8]`: echoes the `t` of a [`LinkRecord::Ping`].
    Pong(u64),
    /// `[0x04][seq 8][n 1][addr 18 × n]`: the sender's candidates (D63, amended), from D64
    /// step 7. At most 154 bytes.
    Candidates {
        /// The sender's sequence number (13-path-control.md, rule 32).
        seq: u64,
        /// The addresses.
        list: Candidates,
    },
    /// `[0x05][seq 8]`: acks the [`LinkRecord::Candidates`] with this `seq`
    /// (13-path-control.md, rule 28).
    CandidatesAck(u64),
}

impl LinkRecord {
    /// Appends the wire form.
    pub fn encode(&self, out: &mut Vec<u8>) {
        match self {
            Self::Confirm => out.push(CONFIRM),
            Self::Ping(t) => push_u64(out, PING, *t),
            Self::Pong(t) => push_u64(out, PONG, *t),
            Self::Candidates { seq, list } => {
                push_u64(out, CANDIDATES, *seq);
                list.encode(out);
            }
            Self::CandidatesAck(seq) => push_u64(out, CANDIDATES_ACK, *seq),
        }
    }

    /// Decodes one record; `None` for an unknown kind, fewer bytes than its fields, or a
    /// candidate list [`Candidates::try_new`] refuses. Never panics.
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        let (&kind, body) = bytes.split_first()?;
        if kind == CONFIRM {
            return Some(Self::Confirm);
        }
        let (n, rest) = body.split_first_chunk::<8>()?;
        let n = u64::from_be_bytes(*n);
        match kind {
            PING => Some(Self::Ping(n)),
            PONG => Some(Self::Pong(n)),
            CANDIDATES => {
                let (list, _) = Candidates::decode(rest)?;
                Some(Self::Candidates { seq: n, list })
            }
            CANDIDATES_ACK => Some(Self::CandidatesAck(n)),
            _ => None,
        }
    }
}

/// `[kind][n 8]`.
fn push_u64(out: &mut Vec<u8>, kind: u8, n: u64) {
    out.push(kind);
    out.extend_from_slice(&n.to_be_bytes());
}

#[cfg(test)]
mod tests;
