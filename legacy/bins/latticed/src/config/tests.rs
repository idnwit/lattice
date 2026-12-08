//! `config` unit tests.

use super::*;
use lattice_control::Source;

fn store(name: &str) -> (PathBuf, ConfigStore) {
    let root = std::env::temp_dir().join(format!("latticed-cfg-{name}-{}", std::process::id()));
    drop(std::fs::remove_dir_all(&root));
    let worker = root.join("worker");
    let lock = DirLock::acquire(&worker, crate::runtime::uid()).unwrap();
    let store = ConfigStore::load(worker.join("config.toml"), Layers::new("h".into()), lock);
    (root, store.unwrap())
}

fn entries(reply: Reply) -> Vec<Entry> {
    match reply {
        Reply::Config { entries } => entries,
        Reply::Failed { code } => panic!("failed: {code}"),
        other => panic!("not a config reply: {other:?}"),
    }
}

#[test]
fn set_writes_the_file_and_applies_live() {
    let (root, mut store) = store("set");
    let mut rx = store.subscribe();
    let reply = store.handle(Request::ConfigSet {
        key: "relay.addr".into(),
        value: "udp://relay.example.com:7400".into(),
    });
    let got = entries(reply);
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].source(), Source::File);
    assert!(rx.has_changed().unwrap(), "watchers see the change");
    let text = std::fs::read_to_string(root.join("worker/config.toml")).unwrap();
    assert_eq!(text, "[relay]\naddr = \"udp://relay.example.com:7400\"\n");
    rx.mark_unchanged();
    let reply = store.handle(Request::ConfigReset {
        key: "relay.addr".into(),
    });
    assert_eq!(entries(reply)[0].value(), "none");
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn refused_requests_leave_the_file_unchanged() {
    let (root, mut store) = store("refuse");
    let path = root.join("worker/config.toml");
    std::fs::write(&path, "name = \"a\"\n").unwrap();
    let cases = [
        (
            Request::ConfigSet {
                key: "nope".into(),
                value: "1".into(),
            },
            "config.unknown_key",
        ),
        (
            Request::ConfigSet {
                key: "listen.addr".into(),
                value: "x".into(),
            },
            "config.invalid_value",
        ),
        (
            Request::ConfigReplace {
                toml: "name = \"b\"\n".into(),
                base_hash: file_hash(b""),
            },
            "config.conflict",
        ),
        (
            Request::ConfigReplace {
                toml: "name =".into(),
                base_hash: file_hash(b"name = \"a\"\n"),
            },
            "config.parse",
        ),
        (Request::Pair { name: None }, "control.unsupported"),
    ];
    for (req, want) in cases {
        let name = format!("{req:?}");
        assert_eq!(store.handle(req), Reply::failed(want), "case={name}");
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(text, "name = \"a\"\n", "case={name}");
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn replace_with_the_right_hash_keeps_the_text() {
    let (root, mut store) = store("replace");
    let text = "# mine\nname = \"b\"\n";
    let got = entries(store.handle(Request::ConfigReplace {
        toml: text.into(),
        base_hash: file_hash(b""),
    }));
    assert_eq!(got.len(), Key::ALL.len());
    assert_eq!(store.current().name(), "b");
    let on_disk = std::fs::read_to_string(root.join("worker/config.toml")).unwrap();
    assert_eq!(on_disk, text, "comments survive");
    std::fs::remove_dir_all(root).unwrap();
}

/// D65, specs/features/settings.md, rules 31b and 37–40: `relay.id` and `relay.pinned_for` lines
/// of an old file are ignored; nothing writes them again.
#[test]
fn old_pin_lines_are_ignored_and_never_written() {
    let (root, mut store) = store("pin");
    let path = root.join("worker/config.toml");
    let old = format!(
        "[relay]\naddr = \"udp://relay.example.com:7400\"\nid = \"{}\"\npinned_for = \"relay.example.com:7400\"\n",
        "ab".repeat(32)
    );
    std::fs::write(&path, &old).unwrap();
    store.reload();
    let relay = store.current().relay().clone();
    assert_eq!(relay.to_string(), "udp://relay.example.com:7400");
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        old,
        "reload writes nothing"
    );
    let got = entries(store.handle(Request::ConfigSet {
        key: "name".into(),
        value: "w".into(),
    }));
    assert_eq!(got.len(), 1);
    let text = std::fs::read_to_string(&path).unwrap();
    assert_eq!(
        text, "name = \"w\"\n\n[relay]\naddr = \"udp://relay.example.com:7400\"\n",
        "the next write drops the old lines"
    );
    std::fs::remove_dir_all(root).unwrap();
}

/// D65, specs/features/settings.md, rules 38 and 44: a relay URL with an id and the removed keys
/// are refused, and the file stays.
#[test]
fn the_relay_id_form_and_keys_are_refused() {
    let (root, mut store) = store("pin-refused");
    let path = root.join("worker/config.toml");
    std::fs::write(&path, "name = \"a\"\n").unwrap();
    let with_id = format!("udp://{}@relay.example.com:7400", "ab".repeat(32));
    let cases = [
        (
            Request::ConfigSet {
                key: "relay.addr".into(),
                value: with_id,
            },
            "config.invalid_value",
        ),
        (
            Request::ConfigSet {
                key: "relay.id".into(),
                value: "ab".repeat(32),
            },
            "config.unknown_key",
        ),
        (
            Request::ConfigReset {
                key: "relay.id".into(),
            },
            "config.unknown_key",
        ),
        (
            Request::ConfigReset {
                key: "relay.pinned_for".into(),
            },
            "config.unknown_key",
        ),
    ];
    for (req, want) in cases {
        let name = format!("{req:?}");
        assert_eq!(store.handle(req), Reply::failed(want), "case={name}");
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(text, "name = \"a\"\n", "case={name}");
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_bad_reload_keeps_the_last_valid_values() {
    let (root, mut store) = store("reload");
    let path = root.join("worker/config.toml");
    std::fs::write(&path, "name = \"good\"\n").unwrap();
    store.reload();
    assert_eq!(store.current().name(), "good");
    std::fs::write(&path, "name = \n").unwrap();
    store.reload();
    assert_eq!(store.current().name(), "good", "last valid values");
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn an_invalid_file_fails_the_start_with_its_code() {
    let root = std::env::temp_dir().join(format!("latticed-cfg-bad-{}", std::process::id()));
    drop(std::fs::remove_dir_all(&root));
    let worker = root.join("worker");
    let lock = DirLock::acquire(&worker, crate::runtime::uid()).unwrap();
    std::fs::write(worker.join("config.toml"), "colour = \"red\"\n").unwrap();
    let err =
        ConfigStore::load(worker.join("config.toml"), Layers::new("h".into()), lock).unwrap_err();
    assert!(
        format!("{err:#}").starts_with("config.unknown_key"),
        "err={err:#}"
    );
    std::fs::remove_dir_all(root).unwrap();
}
