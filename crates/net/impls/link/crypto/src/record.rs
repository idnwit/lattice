use crate::NoiseError;

/// Largest encoded record plaintext in bytes. Bounded so one record fits one datagram
/// with its tag and counter (CX-34, CX-43).
pub const MAX_RECORD_LEN: usize = 1_024;

const TYPE_CONFIRM: u8 = 1;
const TYPE_PING: u8 = 2;
const TYPE_PONG: u8 = 3;
const TYPE_ADDR_EXCHANGE: u8 = 4;
const TYPE_META: u8 = 5;

/// One control record's typed plaintext.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ControlRecord {
    /// Confirms a newly established session.
    Confirm,
    /// A path probe: sequence number and monotonic send timestamp.
    Ping {
        /// Probe sequence number.
        seq: u64,
        /// Monotonic send timestamp, echoed verbatim in the pong. Never wall clock.
        timestamp: u64,
    },
    /// The answer to a ping, echoing its fields.
    Pong {
        /// Echoed probe sequence number.
        seq: u64,
        /// Echoed monotonic timestamp.
        timestamp: u64,
    },
    /// The sender's chains in the unified chain format, opaque to this boundary.
    AddrExchange(Vec<u8>),
    /// Bounded extension metadata owned by the connectivity spec or a later version.
    Meta(Vec<u8>),
}

impl ControlRecord {
    pub(crate) fn encode(&self) -> Result<Vec<u8>, NoiseError> {
        let mut out = Vec::new();
        match self {
            Self::Confirm => out.push(TYPE_CONFIRM),
            Self::Ping { seq, timestamp } => {
                out.push(TYPE_PING);
                out.extend_from_slice(&seq.to_be_bytes());
                out.extend_from_slice(&timestamp.to_be_bytes());
            }
            Self::Pong { seq, timestamp } => {
                out.push(TYPE_PONG);
                out.extend_from_slice(&seq.to_be_bytes());
                out.extend_from_slice(&timestamp.to_be_bytes());
            }
            Self::AddrExchange(bytes) => {
                out.push(TYPE_ADDR_EXCHANGE);
                out.extend_from_slice(bytes);
            }
            Self::Meta(bytes) => {
                out.push(TYPE_META);
                out.extend_from_slice(bytes);
            }
        }
        if out.len() > MAX_RECORD_LEN {
            return Err(NoiseError::Malformed);
        }
        Ok(out)
    }

    pub(crate) fn decode(bytes: &[u8]) -> Result<Self, NoiseError> {
        if bytes.len() > MAX_RECORD_LEN {
            return Err(NoiseError::Malformed);
        }
        let (&ty, rest) = bytes.split_first().ok_or(NoiseError::Malformed)?;
        let fixed = || -> Option<(u64, u64)> {
            let (seq, rest) = rest.split_first_chunk::<8>()?;
            let (timestamp, tail) = rest.split_first_chunk::<8>()?;
            tail.is_empty()
                .then_some((u64::from_be_bytes(*seq), u64::from_be_bytes(*timestamp)))
        };
        match ty {
            TYPE_CONFIRM if rest.is_empty() => Ok(Self::Confirm),
            TYPE_PING => fixed()
                .map(|(seq, timestamp)| Self::Ping { seq, timestamp })
                .ok_or(NoiseError::Malformed),
            TYPE_PONG => fixed()
                .map(|(seq, timestamp)| Self::Pong { seq, timestamp })
                .ok_or(NoiseError::Malformed),
            TYPE_ADDR_EXCHANGE => Ok(Self::AddrExchange(rest.to_vec())),
            TYPE_META => Ok(Self::Meta(rest.to_vec())),
            _ => Err(NoiseError::Malformed),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_roundtrip() {
        let cases = [
            ControlRecord::Confirm,
            ControlRecord::Ping {
                seq: 1,
                timestamp: 2,
            },
            ControlRecord::Pong {
                seq: 3,
                timestamp: 4,
            },
            ControlRecord::AddrExchange(vec![9; 40]),
            ControlRecord::Meta(vec![]),
            ControlRecord::Meta(vec![7; 1_000]),
        ];
        for record in cases {
            let encoded = record.encode().unwrap();
            assert_eq!(
                ControlRecord::decode(&encoded),
                Ok(record),
                "case=roundtrip"
            );
        }
    }

    #[test]
    fn malformed_records_are_rejected() {
        assert_eq!(
            ControlRecord::decode(&[]),
            Err(NoiseError::Malformed),
            "case=empty"
        );
        assert_eq!(
            ControlRecord::decode(&[0]),
            Err(NoiseError::Malformed),
            "case=unknown type"
        );
        assert_eq!(
            ControlRecord::decode(&[TYPE_CONFIRM, 0]),
            Err(NoiseError::Malformed),
            "case=confirm with trailing bytes"
        );
        assert_eq!(
            ControlRecord::decode(&[TYPE_PING, 1, 2]),
            Err(NoiseError::Malformed),
            "case=short ping"
        );
    }

    #[test]
    fn oversized_payloads_are_refused() {
        let big = ControlRecord::Meta(vec![0; MAX_RECORD_LEN]);
        assert_eq!(big.encode(), Err(NoiseError::Malformed), "case=encode");
        assert_eq!(
            ControlRecord::decode(&vec![TYPE_META; MAX_RECORD_LEN + 1]),
            Err(NoiseError::Malformed),
            "case=decode"
        );
    }
}
