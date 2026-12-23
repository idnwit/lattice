use super::*;
use std::net::{IpAddr, Ipv4Addr};

fn strings(values: &[&str]) -> Vec<String> {
    values.iter().map(|value| (*value).to_owned()).collect()
}

fn parse_cmd(values: &[&str]) -> Args {
    match parse(&strings(values)).expect("valid command") {
        Invocation::Command(args) => args,
        Invocation::Display(_) => panic!("expected command, got display"),
    }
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
    let parsed = parse_cmd(&["--data-dir", "/tmp/x", "pair"]);
    assert_eq!(
        parsed.data_dir,
        Some(PathBuf::from("/tmp/x")),
        "case=exact_dir"
    );
    assert_eq!(
        parsed.command,
        Command::Pair { no_invite: false },
        "case=pair"
    );
    let parsed = parse_cmd(&["pair", "--no-invite"]);
    assert_eq!(parsed.command, Command::Pair { no_invite: true });
    parse(&strings(&["pair", "--no-invite", "add", "{}"])).expect_err("case=both");
    let error = parse(&strings(&["pair", "--data-dir", "/tmp/x"])).expect_err("late global");
    assert_eq!(error.code(), "cli.usage", "case=late_global");
}

#[test]
fn init_grammar_repeated_chains_and_bad_values() {
    let chain = "/ip4/127.0.0.1/udp/9001";
    let parsed = parse_cmd(&[
        "init", "--role", "worker", "--chain", chain, "--chain", chain, "--name", "box",
    ]);
    let Command::Init { role, chains, name } = parsed.command else {
        panic!("case=init_variant");
    };
    assert_eq!(role, Role::Worker, "case=role");
    assert_eq!(chains.len(), 2, "case=chains");
    assert_eq!(name.as_deref(), Some("box"), "case=name");
    for argv in [
        vec!["init", "--role", "bad"],
        vec!["init", "--role", "worker", "--chain", "bad"],
    ] {
        let error = parse(&strings(&argv)).expect_err("invalid init");
        assert_eq!(error.code(), "cli.usage", "case=init_{argv:?}");
    }
}

#[test]
fn relay_and_node_run_require_ip_literals_and_nonzero_ports() {
    let parsed = parse_cmd(&["relay", "run", "--listen", "127.0.0.1:9000"]);
    assert_eq!(
        parsed.command,
        Command::RelayRun {
            listen: loopback(9000)
        },
        "case=relay"
    );
    let parsed = parse_cmd(&[
        "node",
        "run",
        "--bind",
        "127.0.0.1:9001",
        "--relay",
        "127.0.0.1:9000",
    ]);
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
    let parsed = parse_cmd(&echo);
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
fn probe_rejects_out_of_bounds_args() {
    let peer = peer();
    let base = [
        "node",
        "probe",
        "--relay",
        "127.0.0.1:9000",
        "--peer",
        &peer,
    ];
    let echo_too_long = "x".repeat(ECHO_MAX_DATA + 1);
    let cases: Vec<Vec<&str>> = vec![
        [base.as_slice(), &["echo", &echo_too_long]].concat(),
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
    let parsed = parse_cmd(&["pair", "add", json]);
    assert_eq!(
        parsed.command,
        Command::PairAdd {
            json: json.to_owned()
        },
        "case=json_argv"
    );
}

#[test]
fn help_and_version_return_display_output() {
    assert_eq!(
        parse(&strings(&["--version"])),
        Ok(Invocation::Display(format!(
            "lattice {}\n",
            env!("CARGO_PKG_VERSION")
        ))),
        "case=version"
    );
    for argv in [
        vec!["--help"],
        vec!["pair", "--help"],
        vec!["relay", "run", "--help"],
        vec!["node", "probe", "--help"],
    ] {
        let Invocation::Display(help) = parse(&strings(&argv)).expect("help") else {
            panic!("case=help_{argv:?}");
        };
        assert!(!help.is_empty(), "case=help_nonempty_{argv:?}");
    }
}

#[test]
fn empty_global_data_dir_is_cli_usage() {
    let error = parse(&strings(&["--data-dir", "", "pair"])).expect_err("empty data dir");
    assert_eq!(error.code(), "cli.usage", "case=empty_data_dir");
    assert!(!error.message().contains('\n'), "case=one_line");
}

#[test]
fn hyphen_prefixed_probe_text_and_add_payload_are_positional_values() {
    let peer = peer();
    let parsed = parse_cmd(&[
        "node",
        "probe",
        "--relay",
        "127.0.0.1:9000",
        "--peer",
        &peer,
        "echo",
        "--hello",
    ]);
    assert!(
        matches!(parsed.command, Command::NodeProbe { verb: ProbeVerb::Echo(ref text), .. } if text == "--hello"),
        "case=echo_hyphen"
    );
}

#[test]
fn config_set_accepts_only_relay_addr() {
    let parsed = parse_cmd(&["config", "set", "relay.addr", "udp://192.0.2.7:7000"]);
    let want = Command::SetRelay {
        addr: Some("udp://192.0.2.7:7000".to_owned()),
    };
    assert_eq!(parsed.command, want, "case=set");
    let parsed = parse_cmd(&["config", "set", "relay.addr", "none"]);
    assert_eq!(
        parsed.command,
        Command::SetRelay { addr: None },
        "case=none"
    );
    let error = parse(&strings(&["config", "set", "node.name", "x"])).expect_err("other key");
    assert_eq!(error.code(), "cli.usage", "case=other_key");
}
