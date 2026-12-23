//! The name a deck sends with a secret (PAIR-80).

use lattice_link_contract::PeerName;
use lattice_pairing::Config;

/// `[node] name`, or the host name without one, or empty when neither is
/// usable.
pub(super) fn local_name(config: &Config) -> PeerName {
    choose(
        config.name(),
        rustix::system::uname().nodename().to_str().ok(),
    )
}

fn choose(configured: Option<&str>, host: Option<&str>) -> PeerName {
    [configured, host]
        .into_iter()
        .flatten()
        .filter(|name| !name.is_empty())
        .find_map(PeerName::new)
        .unwrap_or(PeerName::EMPTY)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_configured_name_wins_then_the_host_then_nothing() {
        let long = "n".repeat(65);
        let cases = [
            ("configured", Some("laptop"), Some("host"), "laptop"),
            ("no_name", None, Some("host"), "host"),
            ("empty_name", Some(""), Some("host"), "host"),
            ("too_long", Some(long.as_str()), Some("host"), "host"),
            ("neither", None, Some(long.as_str()), ""),
            ("control", None, Some("a\nb"), ""),
            ("no_host", None, None, ""),
        ];
        for (case, configured, host, want) in cases {
            assert_eq!(choose(configured, host).as_str(), want, "case={case}");
        }
    }
}
