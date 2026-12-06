//! The home relay URL (specs/features/settings.md, rule 29; specs/core/01-connectivity.md, rule 21).
//! A relay has no id (D65): the URL is `udp://<host>:<port>` or `none`.

use std::fmt;
use std::str::FromStr;

use lattice_sync_proto::{HostError, HostPort};

/// URL scheme of the udp relay.
const SCHEME: &str = "udp://";
/// Text of the "no relay" value.
const NONE: &str = "none";

/// The value of `relay.addr`: `udp://<host>:<port>` or `none`.
///
/// The host is canonical (specs/core/01-connectivity.md, Contact). An `<id>@` form is refused (D65).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RelayAddr {
    /// Direct only: no home relay.
    None,
    /// A home relay.
    Relay {
        /// Where the relay listens.
        at: HostPort,
    },
}

impl FromStr for RelayAddr {
    type Err = HostError;

    fn from_str(s: &str) -> Result<Self, HostError> {
        if s == NONE {
            return Ok(Self::None);
        }
        let rest = s.strip_prefix(SCHEME).ok_or(HostError)?;
        // `HostPort` refuses any `@`: no `<id>@` form (D65).
        Ok(Self::Relay { at: rest.parse()? })
    }
}

impl fmt::Display for RelayAddr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::None => f.write_str(NONE),
            Self::Relay { at } => write!(f, "{SCHEME}{at}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relay_urls_roundtrip_in_canonical_form() {
        for case in [
            "none",
            "udp://relay.example.com:7400",
            "udp://[2001:db8::1]:7400",
        ] {
            let addr: RelayAddr = case.parse().unwrap_or_else(|_| panic!("case={case}"));
            assert_eq!(addr.to_string(), case, "case={case}");
        }
    }

    #[test]
    fn relay_urls_with_a_non_canonical_host_fail() {
        for case in [
            "None",
            "relay.example.com:7400",
            "tcp://relay.example.com:7400",
            "udp://Relay.example.com:7400",
            "udp://relay.example.com.:7400",
            "udp://relay.example.com",
            "udp://abc@relay.example.com:7400",
            "udp://2001:db8::1:7400",
        ] {
            assert_eq!(case.parse::<RelayAddr>(), Err(HostError), "case={case}");
        }
    }

    /// D65, specs/features/settings.md rule 38: a relay URL with `<id>@` is refused, a 64 hex id
    /// included.
    #[test]
    fn a_relay_url_with_an_id_is_refused() {
        let id = "ab".repeat(32);
        for case in [
            format!("udp://{id}@relay.example.com:7400"),
            format!("udp://{id}@[2001:db8::1]:7400"),
            "udp://@relay.example.com:7400".to_owned(),
        ] {
            assert_eq!(case.parse::<RelayAddr>(), Err(HostError), "case={case}");
        }
    }
}
