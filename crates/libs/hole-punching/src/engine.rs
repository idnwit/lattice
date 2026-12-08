use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::time::Duration;

use crate::types::{CandidateState, PunchInput, PunchOutput};
use crate::wire::{PROBE, PROBE_REPLY, parse_probe, probe_bytes};

#[derive(Debug, Clone, Copy)]
struct Candidate {
    state: CandidateState,
    token: u64,
    sent_at: Duration,
}

/// Sans-IO NAT candidate probing engine for one target peer.
#[derive(Debug, Default)]
pub struct PunchEngine {
    candidates: BTreeMap<SocketAddr, Candidate>,
    token_state: u64,
}

impl PunchEngine {
    /// Creates an empty deterministic engine for tests.
    ///
    /// Production callers must use [`Self::with_entropy`] with fresh randomness.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates an engine whose probe tokens are derived from caller-provided entropy.
    #[must_use]
    pub const fn with_entropy(entropy: u64) -> Self {
        Self {
            candidates: BTreeMap::new(),
            token_state: entropy,
        }
    }

    /// Handles one input and returns all immediate outputs.
    pub fn handle(&mut self, input: PunchInput) -> Vec<PunchOutput> {
        match input {
            PunchInput::SetCandidates { candidates, now } => self.set_candidates(candidates, now),
            PunchInput::Datagram { src, bytes, now } => self.datagram(src, bytes, now),
            PunchInput::Tick { now } => self.tick(now),
            PunchInput::NetworkChanged => Vec::new(),
        }
    }

    /// Candidate states keyed by endpoint.
    #[must_use]
    pub fn states(&self) -> BTreeMap<SocketAddr, CandidateState> {
        self.candidates
            .iter()
            .map(|(addr, candidate)| (*addr, candidate.state))
            .collect()
    }

    fn set_candidates(&mut self, addrs: Vec<SocketAddr>, now: Duration) -> Vec<PunchOutput> {
        self.candidates.clear();
        let mut out = Vec::new();
        for addr in addrs {
            let token = self.next_token();
            self.candidates.insert(
                addr,
                Candidate {
                    state: CandidateState::Probing,
                    token,
                    sent_at: now,
                },
            );
            out.push(PunchOutput::Send {
                dst: addr,
                bytes: probe_bytes(PROBE, token),
            });
        }
        out
    }

    fn datagram(&mut self, src: SocketAddr, bytes: Vec<u8>, now: Duration) -> Vec<PunchOutput> {
        let Some((kind, token)) = parse_probe(&bytes) else {
            return vec![PunchOutput::Forward { src, bytes }];
        };
        if kind == PROBE {
            return vec![PunchOutput::Send {
                dst: src,
                bytes: probe_bytes(PROBE_REPLY, token),
            }];
        }
        let Some(candidate) = self.candidates.get_mut(&src) else {
            return Vec::new();
        };
        if candidate.state == CandidateState::Probing && candidate.token == token {
            candidate.state = CandidateState::Up;
            return vec![PunchOutput::CandidateUp {
                candidate: src,
                rtt: now.saturating_sub(candidate.sent_at),
            }];
        }
        Vec::new()
    }

    fn tick(&mut self, now: Duration) -> Vec<PunchOutput> {
        let mut out = Vec::new();
        for (addr, candidate) in &mut self.candidates {
            if candidate.state == CandidateState::Probing
                && now.saturating_sub(candidate.sent_at) >= Duration::from_secs(3)
            {
                candidate.state = CandidateState::Down;
                out.push(PunchOutput::CandidateDown { candidate: *addr });
            }
        }
        out
    }

    fn next_token(&mut self) -> u64 {
        self.token_state = self.token_state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        splitmix64(self.token_state)
    }
}

fn splitmix64(mut value: u64) -> u64 {
    value = value.wrapping_add(0x9e37_79b9_7f4a_7c15);
    value = (value ^ (value >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    value = (value ^ (value >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    value ^ (value >> 31)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::PROBE_REPLY;
    use std::net::{IpAddr, Ipv4Addr};

    fn addr(port: u16) -> SocketAddr {
        SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port)
    }

    #[test]
    fn exact_probe_reply_marks_candidate_up() {
        let candidate = addr(7_000);
        let mut engine = PunchEngine::with_entropy(0x7075_e5f1_a55e_42d9);
        let out = engine.handle(PunchInput::SetCandidates {
            candidates: vec![candidate],
            now: Duration::ZERO,
        });
        let PunchOutput::Send { bytes, .. } = &out[0] else {
            panic!("expected probe send");
        };
        let mut reply = bytes.clone();
        reply[0] = PROBE_REPLY;

        let out = engine.handle(PunchInput::Datagram {
            src: candidate,
            bytes: reply,
            now: Duration::from_millis(25),
        });
        assert!(
            matches!(out[0], PunchOutput::CandidateUp { candidate: got, .. } if got == candidate),
            "case=candidate_up"
        );
        assert_eq!(
            engine.states()[&candidate],
            CandidateState::Up,
            "case=state"
        );
    }

    #[test]
    fn non_probe_datagrams_are_forwarded() {
        let src = addr(7_001);
        let mut engine = PunchEngine::new();
        let out = engine.handle(PunchInput::Datagram {
            src,
            bytes: b"quic".to_vec(),
            now: Duration::ZERO,
        });
        assert!(
            matches!(&out[0], PunchOutput::Forward { src: got, bytes } if *got == src && bytes == b"quic"),
            "case=forward"
        );
        assert!(
            engine
                .handle(PunchInput::Tick {
                    now: Duration::ZERO
                })
                .is_empty()
        );
        assert!(engine.handle(PunchInput::NetworkChanged).is_empty());
    }
}
