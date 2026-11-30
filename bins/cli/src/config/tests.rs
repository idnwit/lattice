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

/// `set <key> <value>`.
fn set<'a>(key: &'a str, value: &'a str) -> Sent<'a> {
    Sent::Set { key, value }
}

/// A scratch dir holding `name` with `bytes`; returns the file path.
fn scratch_file(name: &str, bytes: &[u8]) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ltcfg-explain-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    std::fs::write(&path, bytes).unwrap();
    path
}

/// specs/10-settings.md, rule 46: `Failed{code}` is explained in the daemon's order: the key,
/// then the file, then the value. A bad key in the file never takes the blame for a bad
/// request key, and a file error names its path.
#[test]
fn a_failed_reply_is_explained_in_the_daemon_order() {
    let bad_key = scratch_file("bad-key.toml", b"[relay]\nport = \"1\"\n");
    let bad_value = scratch_file("bad-value.toml", b"[listen]\naddr = \"nope\"\n");
    let binary = scratch_file("binary.toml", &[0xff, 0xfe]);
    let in_file = |path: &Path, e: &str| format!("{e} (in {})", path.display());
    let listen = "config.invalid_value: listen.addr: expected <ip>:<port>";
    let cases = [
        (
            "config.unknown_key",
            set("foo.bar", "1"),
            &bad_key,
            "config.unknown_key: foo.bar".to_owned(),
        ),
        (
            "config.unknown_key",
            Sent::Reset { key: "foo.bar" },
            &bad_key,
            "config.unknown_key: foo.bar".to_owned(),
        ),
        (
            "config.unknown_key",
            set("name", "w1"),
            &bad_key,
            in_file(&bad_key, "config.unknown_key: relay.port"),
        ),
        (
            "config.invalid_value",
            set("name", "w1"),
            &bad_value,
            in_file(&bad_value, listen),
        ),
        (
            "config.invalid_value",
            set("name", " "),
            &bad_value,
            in_file(&bad_value, listen),
        ),
        (
            "config.parse",
            set("name", "w1"),
            &binary,
            format!("config.parse: {}: not UTF-8", binary.display()),
        ),
    ];
    for (code, sent, file, want) in cases {
        assert_eq!(explain(code, sent, file), want, "case={code} {sent:?}");
    }
    for path in [bad_key, bad_value, binary] {
        drop(std::fs::remove_file(path));
    }
}
