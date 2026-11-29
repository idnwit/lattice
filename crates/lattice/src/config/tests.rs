//! `lattice config` unit tests.

use super::*;

/// specs/10-settings.md, rule 43: only another relay `host:port` asks to pair again.
#[test]
fn a_relay_id_change_alone_is_no_relay_change() {
    let id = "7f".repeat(32);
    let pinned = format!("udp://{id}@relay.example.com:7400");
    let cases = [
        ("udp://relay.example.com:7400", pinned.as_str(), false),
        (pinned.as_str(), "udp://relay.example.com:7400", false),
        (
            "udp://relay.example.com:7400",
            "udp://other.example.com:7400",
            true,
        ),
        (
            "udp://relay.example.com:7400",
            "udp://relay.example.com:7401",
            true,
        ),
        ("none", "udp://relay.example.com:7400", true),
        ("udp://relay.example.com:7400", "none", true),
        ("none", "none", false),
    ];
    for (before, after, want) in cases {
        assert_eq!(
            relay_changed(Some(before), Some(after)),
            want,
            "case={before} -> {after}"
        );
    }
}
