use super::*;
use std::net::{IpAddr, Ipv4Addr};

fn strings(values: &[&str]) -> Vec<String> {
    values.iter().map(|value| (*value).to_owned()).collect()
}

fn loopback(port: u16) -> SocketAddr {
    SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port)
}

fn peer() -> String {
    lattice_identity::NodeKey::from_seed([7; 32])
        .node_id()
        .to_hex()
}

#[test]
fn global_data_dir_must_precede_subcommand() {
    let parsed = parse(&strings(&["--data-dir", "/tmp/x", "pair"])).expect("valid global path");
    assert_eq!(
        parsed.data_dir,
        Some(PathBuf::from("/tmp/x")),
        "case=exact_dir"
    );
    assert_eq!(parsed.command, Command::Pair, "case=pair");
    let error = parse(&strings(&["pair", "--data-dir", "/tmp/x"])).expect_err("late global");
    assert_eq!(error.code(), "cli.usage", "case=late_global");
}

#[test]
fn init_grammar_repeated_chains_and_bad_values() {
    let chain = "/ip4/127.0.0.1/udp/9001";
    let parsed = parse(&strings(&[
        "init", "--role", "worker", "--chain", chain, "--chain", chain,
    ]))
    .expect("valid init");
    let Command::Init { role, chains } = parsed.command else {
        panic!("case=init_variant");
    };
    assert_eq!(role, Role::Worker, "case=role");
    assert_eq!(chains.len(), 2, "case=chains");
    for argv in [
        vec!["init"],
        vec!["init", "--role", "bad"],
        vec!["init", "--role", "worker", "--chain", "bad"],
        vec!["init", "--role", "worker", "extra"],
    ] {
        let error = parse(&strings(&argv)).expect_err("invalid init");
        assert_eq!(error.code(), "cli.usage", "case=init_{argv:?}");
    }
}

#[test]
fn relay_and_node_run_require_ip_literals_and_nonzero_ports() {
    let parsed =
        parse(&strings(&["relay", "run", "--listen", "127.0.0.1:9000"])).expect("valid relay");
    assert_eq!(
        parsed.command,
        Command::RelayRun {
            listen: loopback(9000)
        },
        "case=relay"
    );
    let parsed = parse(&strings(&[
        "node",
        "run",
        "--bind",
        "127.0.0.1:9001",
        "--relay",
        "127.0.0.1:9000",
    ]))
    .expect("valid node run");
    assert!(
        matches!(parsed.command, Command::NodeRun { .. }),
        "case=node_run"
    );
    for argv in [
        vec!["relay", "run", "--listen", "localhost:9000"],
        vec!["relay", "run", "--listen", "127.0.0.1:0"],
        vec![
            "node",
            "run",
            "--bind",
            "127.0.0.1:0",
            "--relay",
            "127.0.0.1:9",
        ],
        vec!["node", "run", "--relay", "127.0.0.1:9"],
    ] {
        let error = parse(&strings(&argv)).expect_err("invalid socket grammar");
        assert_eq!(error.code(), "cli.usage", "case=socket_{argv:?}");
    }
}

#[test]
fn probe_verbs_parse_exact_bounds_and_empty_echo() {
    let peer = peer();
    let base = [
        "node",
        "probe",
        "--relay",
        "127.0.0.1:9000",
        "--peer",
        &peer,
    ];
    let echo = [base.as_slice(), &["echo", ""]].concat();
    let parsed = parse(&strings(&echo)).expect("empty echo is one argv");
    assert_eq!(
        parsed.command,
        Command::NodeProbe {
            relay: loopback(9000),
            peer: NodeId::from_hex(&peer).expect("peer"),
            verb: ProbeVerb::Echo(String::new())
        },
        "case=empty_echo"
    );
    for (verb, want) in [
        (vec!["status"], "status"),
        (vec!["stream", "1024", "4096"], "stream"),
        (vec!["channel", "64"], "channel"),
    ] {
        let argv = [base.as_slice(), verb.as_slice()].concat();
        assert!(parse(&strings(&argv)).is_ok(), "case=valid_{want}");
    }
}

#[test]
fn probe_rejects_unknown_extra_missing_and_out_of_bounds_args() {
    let peer = peer();
    let base = [
        "node",
        "probe",
        "--relay",
        "127.0.0.1:9000",
        "--peer",
        &peer,
    ];
    let cases: Vec<Vec<&str>> = vec![
        vec!["node", "probe"],
        [base.as_slice(), &["unknown"]].concat(),
        [base.as_slice(), &["echo"]].concat(),
        [base.as_slice(), &["echo", "a", "b"]].concat(),
        [base.as_slice(), &["stream", "1025", "1"]].concat(),
        [base.as_slice(), &["stream", "1", "4097"]].concat(),
        [base.as_slice(), &["stream", "+1", "1"]].concat(),
        [base.as_slice(), &["channel", "0"]].concat(),
        [base.as_slice(), &["channel", "65"]].concat(),
    ];
    for argv in cases {
        let error = parse(&strings(&argv)).expect_err("invalid probe");
        assert_eq!(error.code(), "cli.usage", "case=probe_{argv:?}");
    }
}

#[test]
fn pair_add_positional_json_is_exactly_one_argv() {
    let json = "{\"version\":1}";
    let parsed = parse(&strings(&["pair", "add", json])).expect("pair add");
    assert_eq!(
        parsed.command,
        Command::PairAdd {
            json: json.to_owned()
        },
        "case=json_argv"
    );
    let error = parse(&strings(&["pair", "add", json, "extra"])).expect_err("extra");
    assert_eq!(error.code(), "cli.usage", "case=extra");
}

#[test]
fn clap_rejects_duplicates_help_and_empty_global_path() {
    for argv in [
        vec!["--data-dir", "", "pair"],
        vec!["--help"],
        vec!["pair", "--help"],
        vec!["relay", "run", "--help"],
        vec!["node", "probe", "--help"],
        vec!["init", "--role", "worker", "--role", "deck"],
        vec!["relay", "run", "--listen", "127.0.0.1:9000", "extra"],
    ] {
        let error = parse(&strings(&argv)).expect_err("invalid clap usage");
        assert_eq!(error.code(), "cli.usage", "case={argv:?}");
        assert!(!error.message().contains('\n'), "case={argv:?}_one_line");
    }
}

#[test]
fn hyphen_prefixed_probe_text_and_add_payload_are_positional_values() {
    let peer = peer();
    let parsed = parse(&strings(&[
        "node",
        "probe",
        "--relay",
        "127.0.0.1:9000",
        "--peer",
        &peer,
        "echo",
        "--hello",
    ]))
    .expect("hyphen echo text");
    assert!(
        matches!(parsed.command, Command::NodeProbe { verb: ProbeVerb::Echo(ref text), .. } if text == "--hello"),
        "case=echo_hyphen"
    );
}
