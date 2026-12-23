use super::*;
use crate::payload::render_own_payload;
use lattice_identity::NodeKey;
use lattice_link_contract::{Chain, NodeId, PeerAddr};
use std::net::{Ipv4Addr, SocketAddr};

fn key(seed: u8) -> NodeKey {
    NodeKey::from_seed([seed; 32])
}

fn chain(port: u16) -> Chain {
    Chain::direct(SocketAddr::from((Ipv4Addr::new(192, 0, 2, 1), port)))
}

fn payload(peer: NodeId, addresses: &[String]) -> String {
    let list = addresses
        .iter()
        .map(|address| format!("\"{address}\""))
        .collect::<Vec<_>>()
        .join(",");
    format!("{{\"version\":1,\"peer_id\":\"{peer}\",\"name\":\"peer\",\"addresses\":[{list}]}}")
}

fn addressed(peer: NodeId, port: u16) -> String {
    PeerAddr::new(peer, chain(port)).to_text()
}

fn error_code(result: Result<PeerPin>) -> &'static str {
    result.err().map_or("", |error| error.code())
}

#[test]
fn payload_validates_unknown_fields_and_dedupes_first_wins() {
    let remote = key(2).node_id();
    let first = addressed(remote, 1000);
    let duplicate = addressed(remote, 1000);
    let second = addressed(remote, 1001);
    let text = format!(
        "{{\"future\":{{\"ignored\":true}},\"version\":1,\"peer_id\":\"{remote}\",\"name\":\"peer\",\"addresses\":[\"{first}\",\"{duplicate}\",\"{second}\"],\"extra\":[1,2]}}"
    );
    let pin = parse_payload(&text, key(1).node_id(), Role::Deck).expect("valid payload");
    assert_eq!(pin.peer_id(), remote);
    assert_eq!(pin.name(), Some("peer"));
    let rendered: Vec<String> = pin.addresses().iter().map(PeerAddr::to_text).collect();
    assert_eq!(rendered, vec![first, second]);
}

#[test]
fn payload_error_boundaries_have_exact_codes() {
    let local = key(1).node_id();
    let remote = key(2).node_id();
    let good_address = addressed(remote, 1000);
    let base = payload(remote, std::slice::from_ref(&good_address));
    let other = key(3).node_id();
    let cases = [
        (format!("{} ", base.repeat(20)), "pair.json"),
        ("not json".to_owned(), "pair.json"),
        (format!("{} {{\"version\":1}}", base), "pair.json"),
        (
            base.replace("\"version\":1", "\"version\":2"),
            "pair.version",
        ),
        (
            base.replace("\"version\":1", "\"version\":1.0"),
            "pair.version",
        ),
        (
            base.replace(&remote.to_hex(), &"0".repeat(63)),
            "pair.peer_id",
        ),
        (
            base.replace(&remote.to_hex(), &"0".repeat(64)),
            "pair.peer_id",
        ),
        (
            base.replace(&good_address, "not-an-address"),
            "pair.address",
        ),
        (
            payload(remote, &[PeerAddr::new(other, chain(1000)).to_text()]),
            "pair.peer_mismatch",
        ),
        (payload(remote, &[]), "pair.no_addresses"),
        (payload(local, &[addressed(local, 1000)]), "pair.self"),
    ];
    for (text, expected) in cases {
        assert_eq!(
            error_code(parse_payload(&text, local, Role::Deck)),
            expected
        );
    }
    assert!(
        parse_payload(&payload(remote, &[]), local, Role::Worker).is_ok(),
        "worker may accept empty addresses"
    );
}

#[test]
fn payload_name_rules_reject_never_trim() {
    let local = key(1).node_id();
    let remote = key(2).node_id();
    let address = addressed(remote, 1000);
    for bad in [
        format!(" {}", "x"),
        format!("{} ", "x"),
        "a\u{7}".to_owned(),
        "x".repeat(65),
    ] {
        let text = payload(remote, std::slice::from_ref(&address)).replace(
            "\"name\":\"peer\"",
            &format!(
                "\"name\":{}",
                serde_json::to_string(&bad).expect("json string")
            ),
        );
        assert_eq!(
            error_code(parse_payload(&text, local, Role::Deck)),
            "pair.json"
        );
    }
    let empty = payload(remote, std::slice::from_ref(&address))
        .replace("\"name\":\"peer\"", "\"name\":\"\"");
    assert!(parse_payload(&empty, local, Role::Deck).is_ok());
    let exactly_64 = "x".repeat(64);
    let boundary = payload(remote, &[address])
        .replace("\"name\":\"peer\"", &format!("\"name\":\"{exactly_64}\""));
    assert!(parse_payload(&boundary, local, Role::Deck).is_ok());
}

#[test]
fn payload_name_null_and_non_string_are_rejected_absent_and_empty_accepted() {
    let local = key(1).node_id();
    let remote = key(2).node_id();
    let address = addressed(remote, 1000);
    let base = payload(remote, std::slice::from_ref(&address));
    for replacement in [
        "\"name\":null",
        "\"name\":7",
        "\"name\":true",
        "\"name\":[\"x\"]",
        "\"name\":{}",
    ] {
        let text = base.replace("\"name\":\"peer\"", replacement);
        assert_eq!(
            error_code(parse_payload(&text, local, Role::Deck)),
            "pair.json",
            "case={replacement}"
        );
    }
    let absent = base.replace("\"name\":\"peer\",", "");
    assert!(
        parse_payload(&absent, local, Role::Deck).is_ok(),
        "case=absent"
    );
    let empty = base.replace("\"name\":\"peer\"", "\"name\":\"\"");
    assert!(
        parse_payload(&empty, local, Role::Deck).is_ok(),
        "case=empty"
    );
}

#[test]
fn payload_size_boundary_is_exact() {
    let local = key(1).node_id();
    let remote = key(2).node_id();
    let address = addressed(remote, 1000);
    let base = payload(remote, &[address]);
    let padding_len = MAX_PAIR_PAYLOAD_BYTES - base.len() - 9;
    let bounded = base.replace(
        "\"addresses\"",
        &format!("\"pad\":\"{}\",\"addresses\"", "x".repeat(padding_len)),
    );
    assert_eq!(bounded.len(), MAX_PAIR_PAYLOAD_BYTES);
    assert!(parse_payload(&bounded, local, Role::Deck).is_ok());
    let over = format!("{bounded} ");
    assert_eq!(
        error_code(parse_payload(&over, local, Role::Deck)),
        "pair.json"
    );
}

#[test]
fn own_payload_is_canonical_fixed_order_and_newline() {
    let own = key(7);
    let text = render_own_payload(
        &own,
        Role::Worker,
        &[chain(9000)],
        Some("work laptop"),
        None,
    );
    let expected = concat!(
        "{\"version\":1,",
        "\"peer_id\":\"ea4a6c63e29c520abef5507b132ec5f9954776aebebe7b92421eea691446d22c\",",
        "\"name\":\"work laptop\",",
        "\"addresses\":[\"ea4a6c63e29c520abef5507b132ec5f9954776aebebe7b92421eea691446d22c@/ip4/192.0.2.1/udp/9000\"]}",
        "\n"
    );
    assert_eq!(text, expected);
    assert!(text.ends_with('\n'));
    assert!(!text.ends_with("\n\n"));

    let deck = render_own_payload(&own, Role::Deck, &[chain(9000)], None, None);
    assert!(deck.contains("\"addresses\":[]"));
    assert!(!deck.contains("\"name\""));
}

#[test]
fn config_roundtrip_duplicate_parse_and_startup_conversion() {
    let peer_id = key(2).node_id();
    let address = PeerAddr::new(peer_id, chain(1000));
    let mut config = Config::new(Role::Worker, vec![chain(9000)], None).expect("config");
    assert!(
        !config
            .upsert_peer(
                PeerPin::new(peer_id, Some("peer".to_owned()), vec![address]).expect("pin")
            )
            .expect("upsert")
    );

    let text = config.to_toml().expect("serialize");
    let loaded = Config::parse(&text).expect("valid config");
    assert_eq!(loaded, config);
    assert_eq!(loaded.role(), Role::Worker);
    assert_eq!(loaded.chains(), &[chain(9000)]);
    let startup = loaded.startup_pins();
    assert_eq!(startup.len(), 1);
    assert_eq!(startup[0].peer_id, peer_id);
    assert_eq!(startup[0].chains, vec![chain(1000)]);

    assert!(Config::parse("not toml").is_err_and(|error| error.code() == "config.parse"));
    assert!(
        Config::parse("[node]\nrole=\"bad\"\nchains=[]\n")
            .is_err_and(|error| error.code() == "config.parse")
    );
    assert!(
        Config::parse("[node]\nrole=\"worker\"\nchains=[\"bad\"]\n")
            .is_err_and(|error| error.code() == "config.parse")
    );

    let entry = format!("[[peers]]\npeer_id=\"{peer_id}\"\naddresses=[]\n");
    let duplicated = format!("[node]\nrole=\"worker\"\nchains=[]\n{entry}{entry}");
    assert!(Config::parse(&duplicated).is_err_and(|error| error.code() == "config.duplicate"));
}

#[test]
fn upsert_repairs_existing_pin_in_place() {
    let first_id = key(2).node_id();
    let second_id = key(3).node_id();
    let mut config = Config::new(Role::Worker, vec![chain(9000)], None).expect("config");
    assert!(
        !config
            .upsert_peer(PeerPin::new(first_id, None, vec![]).expect("pin"))
            .expect("upsert")
    );
    assert!(
        !config
            .upsert_peer(PeerPin::new(second_id, None, vec![]).expect("pin"))
            .expect("upsert")
    );
    let replacement = PeerPin::new(
        first_id,
        Some("renamed".to_owned()),
        vec![PeerAddr::new(first_id, chain(1000))],
    )
    .expect("pin");
    assert!(config.upsert_peer(replacement).expect("upsert"));
    assert_eq!(config.peers().len(), 2);
    assert_eq!(config.peers()[0].peer_id(), first_id);
    assert_eq!(config.peers()[0].name(), Some("renamed"));
    assert_eq!(config.peers()[0].chains(), vec![chain(1000)]);
}

#[test]
fn config_store_roundtrip_and_atomic_failure_preserves_old_file() {
    let temp = tempfile::tempdir().expect("tempdir");
    let config = Config::new(Role::Worker, vec![chain(9000)], None).expect("config");
    save_config(temp.path(), &config).expect("save");
    assert_eq!(load_config(temp.path()).expect("load"), config);

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let original = std::fs::read_to_string(temp.path().join(CONFIG_FILE)).expect("old config");
        let mut permissions = std::fs::metadata(temp.path())
            .expect("metadata")
            .permissions();
        permissions.set_mode(0o500);
        std::fs::set_permissions(temp.path(), permissions).expect("chmod ro");
        let result = save_config(
            temp.path(),
            &Config::new(Role::Deck, vec![], None).expect("deck"),
        );
        permissions = std::fs::metadata(temp.path())
            .expect("metadata")
            .permissions();
        permissions.set_mode(0o700);
        std::fs::set_permissions(temp.path(), permissions).expect("chmod rw");
        assert!(result.is_err_and(|error| error.code() == "config.io"));
        assert_eq!(
            std::fs::read_to_string(temp.path().join(CONFIG_FILE)).expect("preserved config"),
            original
        );
    }
}

#[test]
fn identity_is_owner_only_stable_and_corruption_is_explicit() {
    let temp = tempfile::tempdir().expect("tempdir");
    let first = load_or_create_identity(temp.path()).expect("create identity");
    let second = load_or_create_identity(temp.path()).expect("reuse identity");
    assert_eq!(first.node_id(), second.node_id());
    let path = temp.path().join(IDENTITY_KEY_FILE);
    assert_eq!(std::fs::metadata(&path).expect("metadata").len(), 32);

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        assert_eq!(
            std::fs::metadata(&path)
                .expect("metadata")
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
    }

    std::fs::write(&path, [1_u8; 31]).expect("corrupt");
    assert!(
        load_or_create_identity(temp.path()).is_err_and(|error| error.code() == "identity.corrupt")
    );
    assert_eq!(std::fs::read(&path).expect("corrupt bytes"), vec![1_u8; 31]);
}

#[test]
fn identity_creation_leaves_no_temporary_files_and_one_stable_key() {
    let temp = tempfile::tempdir().expect("tempdir");
    let first = load_or_create_identity(temp.path()).expect("create identity");
    let entries: Vec<_> = std::fs::read_dir(temp.path())
        .expect("read dir")
        .map(|entry| entry.expect("entry").file_name())
        .collect();
    assert_eq!(
        entries,
        vec![std::ffi::OsString::from(IDENTITY_KEY_FILE)],
        "case=no temp files"
    );
    assert_eq!(
        load_or_create_identity(temp.path())
            .expect("stable")
            .node_id(),
        first.node_id(),
        "case=stable"
    );
    // Concurrent first-use creation: every racer observes exactly one identity,
    // and the final file is always the complete 32-byte winner, never partial.
    let racing = tempfile::tempdir().expect("tempdir");
    let mut handles = Vec::new();
    for _ in 0..8 {
        let dir = racing.path().to_path_buf();
        handles.push(std::thread::spawn(move || {
            load_or_create_identity(&dir).map(|key| key.node_id())
        }));
    }
    let ids: Vec<_> = handles
        .into_iter()
        .map(|handle| handle.join().expect("no panic").expect("created"))
        .collect();
    assert!(
        ids.windows(2).all(|pair| pair[0] == pair[1]),
        "case=one winner"
    );
    let bytes = std::fs::read(racing.path().join(IDENTITY_KEY_FILE)).expect("final file");
    assert_eq!(bytes.len(), 32, "case=complete final file");
    assert_eq!(
        std::fs::read_dir(racing.path())
            .expect("read dir")
            .filter(|entry| entry
                .as_ref()
                .expect("entry")
                .file_name()
                .to_string_lossy()
                .ends_with(".tmp"))
            .count(),
        0,
        "case=temp files cleaned"
    );
}

fn os(text: &str) -> &std::ffi::OsStr {
    std::ffi::OsStr::new(text)
}

#[test]
fn data_dir_precedence_is_exact() {
    let home = std::path::Path::new("/home");
    assert_eq!(
        data_dir_from_env(Some(os("/override")), Some(os("/xdg")), Some(home)),
        Some(std::path::PathBuf::from("/override"))
    );
    #[cfg(target_os = "macos")]
    assert_eq!(
        data_dir_from_env(None, Some(os("/xdg")), Some(home)),
        Some(std::path::PathBuf::from(
            "/home/Library/Application Support/lattice"
        ))
    );
    #[cfg(not(target_os = "macos"))]
    {
        assert_eq!(
            data_dir_from_env(None, Some(os("/xdg")), Some(home)),
            Some(std::path::PathBuf::from("/xdg/lattice"))
        );
        assert_eq!(
            data_dir_from_env(None, None, Some(home)),
            Some(std::path::PathBuf::from("/home/.local/share/lattice"))
        );
    }
}

/// A missing or empty home never fabricates a literal relative `~` path:
/// resolution fails explicitly as `None` on both Linux- and macOS-style inputs.
#[test]
fn data_dir_without_home_fails_explicitly_never_fabricates_tilde() {
    assert_eq!(data_dir_from_env(None, None, None), None, "case=no home");
    let empty = std::path::Path::new("");
    assert_eq!(
        data_dir_from_env(None, None, Some(empty)),
        None,
        "case=empty home"
    );
    #[cfg(not(target_os = "macos"))]
    assert_eq!(
        data_dir_from_env(None, Some(os("/xdg")), None),
        Some(std::path::PathBuf::from("/xdg/lattice")),
        "case=xdg needs no home"
    );
    // The Linux xdg fallback never consults home, but every home-dependent
    // fallback resolution above is `None` instead of `PathBuf::from("~")`.
}

/// Unix non-UTF8 override paths are honored byte-exactly, never dropped or
/// lossy-converted.
#[cfg(unix)]
#[test]
fn data_dir_honors_non_utf8_unix_overrides() {
    use std::os::unix::ffi::OsStrExt as _;
    let override_dir = std::ffi::OsStr::from_bytes(b"/non\xffutf8-override");
    assert_eq!(
        data_dir_from_env(Some(override_dir), None, None),
        Some(std::path::PathBuf::from(override_dir)),
        "case=override"
    );
    #[cfg(not(target_os = "macos"))]
    {
        let xdg = std::ffi::OsStr::from_bytes(b"/non\xffutf8-xdg");
        let resolved = data_dir_from_env(None, Some(xdg), None).expect("xdg resolves");
        let mut expected = std::path::PathBuf::from(xdg);
        expected.push("lattice");
        assert_eq!(resolved, expected, "case=xdg");
    }
}

#[test]
fn data_dir_matches_process_env_resolution() {
    assert_eq!(
        data_dir(),
        data_dir_from_env(
            std::env::var_os("LATTICE_DATA_DIR").as_deref(),
            std::env::var_os("XDG_DATA_HOME").as_deref(),
            std::env::home_dir().as_deref(),
        ),
        "case=process-env"
    );
}

#[test]
fn stable_error_codes_cover_spec_table() {
    let codes = [
        PairingError::PairJson,
        PairingError::PairVersion,
        PairingError::PairPeerId,
        PairingError::PairAddress,
        PairingError::PairPeerMismatch,
        PairingError::PairNoAddresses,
        PairingError::PairSelf,
        PairingError::ConfigParse,
        PairingError::ConfigDuplicate,
        PairingError::IdentityCorrupt,
    ]
    .map(|error| error.code());
    assert_eq!(
        codes,
        [
            "pair.json",
            "pair.version",
            "pair.peer_id",
            "pair.address",
            "pair.peer_mismatch",
            "pair.no_addresses",
            "pair.self",
            "config.parse",
            "config.duplicate",
            "identity.corrupt"
        ]
    );
}

#[test]
fn node_name_roundtrips_and_renders_in_payload() {
    let config = Config::new(
        Role::Worker,
        vec![chain(9000)],
        Some("work worker".to_owned()),
    )
    .expect("config");
    assert_eq!(config.name(), Some("work worker"));
    let text = config.to_toml().expect("serialize");
    assert!(text.contains("name = \"work worker\""), "text={text}");
    let loaded = Config::parse(&text).expect("parse");
    assert_eq!(loaded, config);
    assert_eq!(loaded.name(), Some("work worker"));

    let own = key(7);
    let payload = render_config_payload(&loaded, &own);
    assert!(
        payload.contains("\"name\":\"work worker\""),
        "payload={payload}"
    );
    assert!(payload.ends_with('\n'));
    assert!(!payload.ends_with("\n\n"));

    let unnamed = Config::new(Role::Worker, vec![chain(9000)], None).expect("config");
    assert!(!unnamed.to_toml().expect("serialize").contains("name"));
    assert!(
        !render_config_payload(&unnamed, &own).contains("\"name\""),
        "case=absent"
    );
}

#[test]
fn config_chain_bound_keeps_rendered_payload_within_budget() {
    use std::net::Ipv6Addr;
    // Worst-case chain text: eight incompressible 4-hex-digit IPv6 groups,
    // a five-digit port, and the relay marker — 60 bytes of chain text.
    let worst = Chain::relayed(SocketAddr::new(
        Ipv6Addr::new(
            0xffff, 0xffff, 0xffff, 0xffff, 0xffff, 0xffff, 0xffff, 0xffff,
        )
        .into(),
        65535,
    ));
    assert_eq!(worst.to_text().len(), 60, "case=worst chain text");
    // Worst-case name: 64 characters of 4-byte UTF-8, 256 bytes.
    let name = "\u{10000}".repeat(64);
    let chains = vec![worst; MAX_CONFIG_CHAINS];
    let config = Config::new(Role::Worker, chains, Some(name)).expect("16 chains valid");
    let payload = render_config_payload(&config, &key(7));
    assert!(
        payload.len() <= MAX_PAIR_PAYLOAD_BYTES,
        "case=bounded len={} budget={MAX_PAIR_PAYLOAD_BYTES}",
        payload.len()
    );

    let over = vec![worst; MAX_CONFIG_CHAINS + 1];
    assert!(
        Config::new(Role::Worker, over.clone(), None)
            .is_err_and(|error| error.code() == "config.parse"),
        "case=new rejects 17"
    );
    let chain_text = worst.to_text();
    let entries = over
        .iter()
        .map(|_| format!("\"{chain_text}\""))
        .collect::<Vec<_>>()
        .join(",");
    let toml_text = format!("[node]\nrole=\"worker\"\nchains=[{entries}]\n");
    assert!(
        Config::parse(&toml_text).is_err_and(|error| error.code() == "config.parse"),
        "case=parse rejects 17"
    );
}

#[test]
fn constructors_enforce_load_invariants() {
    let peer_id = key(2).node_id();
    let address = PeerAddr::new(peer_id, chain(1000));
    let other = key(3).node_id();

    // Invalid pins can never exist in memory.
    for bad_name in [
        " x".to_owned(),
        "x ".to_owned(),
        "a\u{7}".to_owned(),
        "x".repeat(65),
    ] {
        assert!(
            PeerPin::new(peer_id, Some(bad_name), vec![address])
                .is_err_and(|error| error.code() == "config.parse"),
            "case=bad_name"
        );
    }
    assert!(
        PeerPin::new(peer_id, None, vec![PeerAddr::new(other, chain(1000))])
            .is_err_and(|error| error.code() == "config.parse"),
        "case=mismatched_address"
    );
    let mut small_order = [0u8; 32];
    small_order[0] = 1;
    assert!(
        PeerPin::new(NodeId::from_bytes(small_order), None, vec![])
            .is_err_and(|error| error.code() == "config.parse"),
        "case=invalid_identity"
    );

    // A worker without advertised chains can never exist in memory.
    assert!(
        Config::new(Role::Worker, vec![], None).is_err_and(|error| error.code() == "config.parse"),
        "case=worker_no_chains"
    );
    assert!(
        Config::new(Role::Worker, vec![chain(9000)], Some(" bad".to_owned()))
            .is_err_and(|error| error.code() == "config.parse"),
        "case=bad_node_name"
    );
    // A deck may carry no chains and no name.
    assert!(
        Config::new(Role::Deck, vec![], None).is_ok(),
        "case=deck_empty"
    );

    // A deck never pins an undialable peer; the failed upsert changes nothing.
    let mut deck = Config::new(Role::Deck, vec![], None).expect("deck");
    assert!(
        deck.upsert_peer(PeerPin::new(peer_id, None, vec![]).expect("pin"))
            .is_err_and(|error| error.code() == "config.parse"),
        "case=deck_empty_peer"
    );
    assert!(deck.peers().is_empty(), "case=unchanged");
    assert!(
        deck.upsert_peer(PeerPin::new(peer_id, None, vec![address]).expect("pin"))
            .is_ok_and(|replaced| !replaced),
        "case=deck_dialable"
    );
}

#[test]
fn load_enforces_role_invariants() {
    assert!(
        Config::parse("[node]\nrole=\"worker\"\nchains=[]\n")
            .is_err_and(|error| error.code() == "config.parse"),
        "case=worker_no_chains"
    );
    assert!(
        Config::parse("[node]\nrole=\"worker\"\nname=\" bad\"\nchains=[]\n")
            .is_err_and(|error| error.code() == "config.parse"),
        "case=bad_node_name"
    );
    let peer_id = key(2).node_id();
    let deck_empty_peer = format!(
        "[node]\nrole=\"deck\"\nchains=[]\n[[peers]]\npeer_id=\"{peer_id}\"\naddresses=[]\n"
    );
    assert!(
        Config::parse(&deck_empty_peer).is_err_and(|error| error.code() == "config.parse"),
        "case=deck_empty_peer"
    );
    let chain_text = chain(9000).to_text();
    let worker_empty_peer = format!(
        "[node]\nrole=\"worker\"\nchains=[\"{chain_text}\"]\n[[peers]]\npeer_id=\"{peer_id}\"\naddresses=[]\n"
    );
    assert!(
        Config::parse(&worker_empty_peer).is_ok(),
        "case=worker_may_pin_addressless_peer"
    );
}

#[test]
fn upsert_and_save_failure_leaves_memory_and_disk_untouched() {
    let temp = tempfile::tempdir().expect("tempdir");
    let mut config = Config::new(Role::Worker, vec![chain(9000)], None).expect("config");
    save_config(temp.path(), &config).expect("save");
    let before = config.clone();
    let disk_before = std::fs::read_to_string(temp.path().join(CONFIG_FILE)).expect("disk");

    let peer_id = key(2).node_id();
    let pin = PeerPin::new(peer_id, None, vec![]).expect("pin");
    // Role-invalid pins fail before any persistence or mutation.
    let mut deck = Config::new(Role::Deck, vec![], None).expect("deck");
    save_config(temp.path(), &deck).expect("save deck");
    let deck_before = std::fs::read_to_string(temp.path().join(CONFIG_FILE)).expect("disk");
    assert!(
        upsert_and_save_config(temp.path(), &mut deck, pin)
            .is_err_and(|error| error.code() == "config.parse"),
        "case=invalid_pin"
    );
    assert_eq!(deck, Config::new(Role::Deck, vec![], None).expect("deck"));
    assert_eq!(
        std::fs::read_to_string(temp.path().join(CONFIG_FILE)).expect("disk"),
        deck_before,
        "case=disk_untouched"
    );

    // Write failures leave memory exactly as before.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        save_config(temp.path(), &config).expect("restore worker config");
        let pin = PeerPin::new(key(3).node_id(), None, vec![]).expect("pin");
        let mut permissions = std::fs::metadata(temp.path())
            .expect("metadata")
            .permissions();
        permissions.set_mode(0o500);
        std::fs::set_permissions(temp.path(), permissions).expect("chmod ro");
        let result = upsert_and_save_config(temp.path(), &mut config, pin);
        let mut permissions = std::fs::metadata(temp.path())
            .expect("metadata")
            .permissions();
        permissions.set_mode(0o700);
        std::fs::set_permissions(temp.path(), permissions).expect("chmod rw");
        assert!(result.is_err_and(|error| error.code() == "config.io"));
        assert_eq!(config, before, "case=memory_unchanged");
        assert_eq!(
            std::fs::read_to_string(temp.path().join(CONFIG_FILE)).expect("disk"),
            disk_before,
            "case=disk_unchanged"
        );
    }
}

#[test]
fn upsert_and_save_persists_then_updates_memory() {
    let temp = tempfile::tempdir().expect("tempdir");
    let mut config = Config::new(Role::Worker, vec![chain(9000)], None).expect("config");
    save_config(temp.path(), &config).expect("save");
    let peer_id = key(2).node_id();
    let pin = PeerPin::new(peer_id, Some("peer".to_owned()), vec![]).expect("pin");
    assert!(!upsert_and_save_config(temp.path(), &mut config, pin).expect("upsert"));
    assert_eq!(config.peers().len(), 1, "case=memory");
    let loaded = load_config(temp.path()).expect("load");
    assert_eq!(loaded, config, "case=disk_matches_memory");
}

#[cfg(unix)]
#[test]
fn loose_identity_permissions_are_identity_io() {
    use std::os::unix::fs::PermissionsExt as _;
    let temp = tempfile::tempdir().expect("tempdir");
    load_or_create_identity(temp.path()).expect("create identity");
    let path = temp.path().join(IDENTITY_KEY_FILE);
    let mut permissions = std::fs::metadata(&path).expect("metadata").permissions();
    permissions.set_mode(0o644);
    std::fs::set_permissions(&path, permissions).expect("chmod");
    assert!(
        load_or_create_identity(temp.path()).is_err_and(|error| error.code() == "identity.io"),
        "case=loose_rejected"
    );
    // The file is never regenerated or altered.
    assert_eq!(std::fs::metadata(&path).expect("metadata").len(), 32);
    let mut permissions = std::fs::metadata(&path).expect("metadata").permissions();
    permissions.set_mode(0o400);
    std::fs::set_permissions(&path, permissions).expect("chmod");
    assert!(
        load_or_create_identity(temp.path()).is_ok(),
        "case=owner_only_read_ok"
    );
}

#[test]
fn serialized_configs_always_load() {
    // Write-path invariant: whatever constructors and upserts accept roundtrips.
    let peer_id = key(2).node_id();
    let address = PeerAddr::new(peer_id, chain(1000));
    let mut worker =
        Config::new(Role::Worker, vec![chain(9000)], Some("w".to_owned())).expect("worker");
    worker
        .upsert_peer(PeerPin::new(peer_id, None, vec![]).expect("pin"))
        .expect("upsert");
    let mut deck = Config::new(Role::Deck, vec![], None).expect("deck");
    deck.upsert_peer(PeerPin::new(peer_id, None, vec![address]).expect("pin"))
        .expect("upsert");
    for config in [worker, deck] {
        let text = config.to_toml().expect("serialize");
        assert_eq!(Config::parse(&text).expect("roundtrip"), config);
    }
}
