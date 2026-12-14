//! `[worker] project_roots` rules PAIR-43 to PAIR-48.

use super::*;
use lattice_identity::NodeKey;
use lattice_link_contract::{Chain, PeerAddr};

fn worker() -> String {
    let chain = Chain::direct("192.0.2.1:9000".parse().expect("socket addr")).to_text();
    format!("[node]\nrole = \"worker\"\nchains = [\"{chain}\"]\n")
}

fn deck() -> String {
    "[node]\nrole = \"deck\"\nchains = []\n".to_owned()
}

fn with_worker(table: &str) -> String {
    format!("{}\n[worker]\n{table}\n", worker())
}

#[test]
fn project_roots_are_optional_and_absent_means_no_additional_roots() {
    let config = Config::parse(&worker()).expect("PAIR-43: no [worker] table");
    assert_eq!(config.project_roots(), &[] as &[String], "case=absent");
}

#[test]
fn project_roots_parse_absolute_path_entries() {
    let config = Config::parse(&with_worker("project_roots = [\"/srv/a\", \"/srv/b\"]"))
        .expect("PAIR-43 entries");
    assert_eq!(
        config.project_roots(),
        &["/srv/a".to_owned(), "/srv/b".to_owned()],
        "case=parsed"
    );
}

#[test]
fn non_absolute_or_non_string_entries_are_config_parse() {
    let cases = [
        "project_roots = [\"relative\"]",
        "project_roots = [\"\"]",
        "project_roots = [\"a/b\"]",
        "project_roots = [1]",
        "project_roots = [true]",
        "project_roots = \"/srv/a\"",
    ];
    for table in cases {
        let error = Config::parse(&with_worker(table)).expect_err("PAIR-44");
        assert_eq!(error.code(), "config.parse", "case={table}");
    }
}

#[test]
fn an_unknown_worker_key_is_config_parse() {
    let error = Config::parse(&with_worker("project_roots = []\nextra = 1\n"))
        .expect_err("unknown [worker] key");
    assert_eq!(error.code(), "config.parse", "case=unknown_key");
}

#[test]
fn a_worker_table_in_a_deck_config_is_config_parse() {
    let cases = ["project_roots = [\"/srv/a\"]", "project_roots = []", ""];
    for table in cases {
        let text = format!("{}\n[worker]\n{table}\n", deck());
        let error = Config::parse(&text).expect_err("PAIR-48");
        assert_eq!(error.code(), "config.parse", "case={table}");
    }
}

#[test]
fn project_roots_roundtrip_and_survive_a_pairing_rewrite() {
    let dir = tempfile::tempdir().expect("data dir");
    let text = with_worker("project_roots = [\"/srv/a\"]");
    std::fs::write(dir.path().join(CONFIG_FILE), &text).expect("seed config");
    let mut config = load_config(dir.path()).expect("load");
    let peer = NodeKey::from_seed([9; 32]).node_id();
    let chain = Chain::direct("192.0.2.9:9001".parse().expect("socket addr"));
    let pin = PeerPin::new(peer, None, vec![PeerAddr::new(peer, chain)]).expect("pin");
    upsert_and_save_config(dir.path(), &mut config, pin).expect("PAIR-42 rewrite");
    let reloaded = load_config(dir.path()).expect("reload");
    assert_eq!(
        reloaded.project_roots(),
        &["/srv/a".to_owned()],
        "case=kept"
    );
    let rendered = reloaded.to_toml().expect("toml");
    assert!(
        rendered.contains("project_roots = [\"/srv/a\"]"),
        "case=form {rendered}"
    );
}

#[test]
fn project_roots_never_enter_the_peer_payload() {
    let dir = tempfile::tempdir().expect("data dir");
    let config = Config::parse(&with_worker("project_roots = [\"/srv/a\"]")).expect("config");
    let key = load_or_create_identity(dir.path()).expect("identity");
    let payload = render_config_payload(&config, &key);
    assert!(!payload.contains("/srv/a"), "case=PAIR-47 {payload}");
}
