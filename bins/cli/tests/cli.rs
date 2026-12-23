#![expect(missing_docs, reason = "integration test crate")]
#![expect(
    clippy::expect_used,
    clippy::panic,
    reason = "test failures are explicit harness failures"
)]

use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
#[cfg(unix)]
use std::os::unix::ffi::OsStringExt as _;
use std::path::Path;
use std::process::{Child, Command, Output, Stdio};

const BIN: &str = env!("CARGO_BIN_EXE_lattice");
const RESTART_WARNING: &str = "warning: restart required for pairing changes to take effect\n";

fn loopback(port: u16) -> SocketAddr {
    SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port)
}

fn free_ports<const N: usize>() -> [u16; N] {
    let sockets: Vec<UdpSocket> = (0..N)
        .map(|_| UdpSocket::bind(loopback(0)).expect("reserve udp port"))
        .collect();
    let ports: Vec<u16> = sockets
        .iter()
        .map(|socket| socket.local_addr().expect("local addr").port())
        .collect();
    ports.try_into().expect("exact ports")
}

fn invoke(args: &[String]) -> Output {
    Command::new(BIN)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .expect("spawn lattice")
}

fn strings(args: &[&str]) -> Vec<String> {
    args.iter().map(|arg| (*arg).to_owned()).collect()
}

fn ok(args: &[String]) -> Output {
    let output = invoke(args);
    assert!(
        output.status.success(),
        "case=success stderr={}",
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

fn fail(args: &[String]) -> Output {
    let output = invoke(args);
    assert!(!output.status.success(), "case=must_fail args={args:?}");
    output
}

fn data_args(dir: &Path) -> Vec<String> {
    vec!["--data-dir".to_owned(), dir.to_string_lossy().into_owned()]
}

fn init(dir: &Path, role: &str, chains: &[String]) {
    let mut args = data_args(dir);
    args.push("init".to_owned());
    args.push("--role".to_owned());
    args.push(role.to_owned());
    for chain in chains {
        args.push("--chain".to_owned());
        args.push(chain.clone());
    }
    let output = ok(&args);
    assert!(output.stdout.is_empty(), "case=init_stdout");
    assert!(output.stderr.is_empty(), "case=init_stderr");
}

fn pair_payload(dir: &Path) -> String {
    let mut args = data_args(dir);
    args.extend(strings(&["pair", "--no-invite"]));
    let output = ok(&args);
    assert!(output.stderr.is_empty(), "case=pair_stderr");
    String::from_utf8(output.stdout).expect("payload utf8")
}

fn pair_add(dir: &Path, payload: &str) -> Output {
    let mut args = data_args(dir);
    args.extend(strings(&["pair", "add"]));
    args.push(payload.to_owned());
    ok(&args)
}

fn peer_id(payload: &str) -> String {
    serde_json::from_str::<serde_json::Value>(payload)
        .expect("payload json")
        .get("peer_id")
        .expect("peer id field")
        .as_str()
        .expect("peer id string")
        .to_owned()
}

fn direct_chain(port: u16) -> String {
    format!("/ip4/127.0.0.1/udp/{port}")
}

fn wait_udp_bound(port: u16) {
    for _ in 0..100 {
        if UdpSocket::bind(loopback(port)).is_err() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("udp port {port} was not bound by the harness process");
}

struct ChildGuard(Child);

impl ChildGuard {
    fn spawn(args: &[String]) -> Self {
        let child = Command::new(BIN)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn long-running lattice");
        Self(child)
    }
}

impl Drop for ChildGuard {
    fn drop(&mut self) {
        let _ignored = self.0.kill();
        let _ignored = self.0.wait();
    }
}

#[cfg(unix)]
#[test]
fn non_utf8_argv_is_cli_usage_not_a_panic() {
    let output = Command::new(BIN)
        .arg(std::ffi::OsString::from_vec(vec![0xff, b'a']))
        .stdin(Stdio::null())
        .output()
        .expect("spawn lattice with non-utf8 argv");
    assert!(!output.status.success(), "case=must_fail");
    assert_eq!(
        output.stderr,
        b"cli.usage: arguments must be valid UTF-8
",
        "case=stable_usage_error"
    );
}

#[test]
fn init_pair_and_pair_add_validation_and_restart_warning() {
    let local = tempfile::tempdir().expect("local tempdir");
    let remote = tempfile::tempdir().expect("remote tempdir");
    let [local_port, remote_port] = free_ports();
    init(local.path(), "deck", &[]);
    init(remote.path(), "worker", &[direct_chain(remote_port)]);
    let before = std::fs::read_to_string(local.path().join("config.toml")).expect("config");
    init(local.path(), "deck", &[]);
    let after = std::fs::read_to_string(local.path().join("config.toml")).expect("config after");
    assert_eq!(after, before, "case=valid_config_unchanged");
    assert!(local_port > 0, "case=ports_used");

    let payload = pair_payload(remote.path());
    assert!(
        payload.starts_with("{\"version\":1,\"peer_id\":\""),
        "case=field_order"
    );
    assert!(payload.ends_with("}\n"), "case=one_newline");
    assert!(
        payload.contains(&direct_chain(remote_port)),
        "case=embedded_chain"
    );
    let added = pair_add(local.path(), &payload);
    assert!(added.stdout.is_empty(), "case=pair_add_stdout");
    assert_eq!(
        added.stderr,
        RESTART_WARNING.as_bytes(),
        "case=restart_warning"
    );
    let config = std::fs::read_to_string(local.path().join("config.toml")).expect("pinned config");
    assert!(config.contains(&peer_id(&payload)), "case=pin_persisted");
}

#[test]
fn negative_config_usage_self_null_name_and_absent_pin_classes() {
    let missing = tempfile::tempdir().expect("missing tempdir");
    let mut args = data_args(missing.path());
    args.push("pair".to_owned());
    let output = fail(&args);
    assert!(
        output.stderr.starts_with(b"config.io: "),
        "case=missing_config"
    );

    let output = fail(&strings(&["wat"]));
    assert!(
        output.stderr.starts_with(b"cli.usage: "),
        "case=unknown_args"
    );

    let dir = tempfile::tempdir().expect("tempdir");
    let [port] = free_ports();
    init(dir.path(), "worker", &[direct_chain(port)]);
    let own = pair_payload(dir.path());
    let output = {
        let mut args = data_args(dir.path());
        args.extend(strings(&["pair", "add"]));
        args.push(own.clone());
        fail(&args)
    };
    assert!(output.stderr.starts_with(b"pair.self: "), "case=self_pair");

    let null_name = own.replace("\"peer_id\":", "\"name\":null,\"peer_id\":");
    let output = {
        let mut args = data_args(dir.path());
        args.extend(strings(&["pair", "add"]));
        args.push(null_name);
        fail(&args)
    };
    assert!(output.stderr.starts_with(b"pair.json: "), "case=null_name");

    let peer = lattice_identity::NodeKey::from_seed([8; 32])
        .node_id()
        .to_hex();
    let mut args = data_args(dir.path());
    args.extend(strings(&[
        "node",
        "probe",
        "--relay",
        "127.0.0.1:9",
        "--peer",
        &peer,
        "status",
    ]));
    let output = fail(&args);
    assert!(
        output.stderr.starts_with(b"cli.config: "),
        "case=absent_pin"
    );
}

#[test]
fn startup_failure_classes_are_stable() {
    let missing = tempfile::tempdir().expect("missing tempdir");
    let [node_port, relay_port] = free_ports();
    let mut args = data_args(missing.path());
    args.extend(strings(&[
        "node",
        "run",
        "--bind",
        &format!("127.0.0.1:{node_port}"),
        "--relay",
        &format!("127.0.0.1:{relay_port}"),
    ]));
    let output = fail(&args);
    assert!(
        output.stderr.starts_with(b"config.io: "),
        "case=node_missing_config"
    );

    let holder = UdpSocket::bind(loopback(relay_port)).expect("hold relay port");
    let output = fail(&strings(&[
        "relay",
        "run",
        "--listen",
        &format!("127.0.0.1:{relay_port}"),
    ]));
    assert!(
        output.stderr.starts_with(b"cli.io: "),
        "case=relay_bind_conflict"
    );
    drop(holder);
}

#[test]
fn two_node_probe_status_echo_stream_and_channel_end_to_end() {
    let worker = tempfile::tempdir().expect("worker tempdir");
    let deck = tempfile::tempdir().expect("deck tempdir");
    let [relay_port, worker_port] = free_ports();
    init(worker.path(), "worker", &[direct_chain(worker_port)]);
    init(deck.path(), "deck", &[]);
    let worker_payload = pair_payload(worker.path());
    let deck_payload = pair_payload(deck.path());
    pair_add(deck.path(), &worker_payload);
    pair_add(worker.path(), &deck_payload);
    let worker_peer = peer_id(&worker_payload);
    let relay_addr = format!("127.0.0.1:{relay_port}");
    let worker_addr = format!("127.0.0.1:{worker_port}");

    let _relay = ChildGuard::spawn(&strings(&["relay", "run", "--listen", &relay_addr]));
    wait_udp_bound(relay_port);
    let mut node_args = data_args(worker.path());
    node_args.extend(strings(&[
        "node",
        "run",
        "--bind",
        &worker_addr,
        "--relay",
        &relay_addr,
    ]));
    let _node = ChildGuard::spawn(&node_args);
    wait_udp_bound(worker_port);
    std::thread::sleep(std::time::Duration::from_millis(100));

    for (verb, want) in [
        (vec!["status"], "ok status up direct\n".to_owned()),
        (vec!["echo", "hello"], "ok echo 5\n".to_owned()),
        (vec!["echo", ""], "ok echo 0\n".to_owned()),
        (vec!["stream", "5", "7"], "ok stream 35\n".to_owned()),
        (vec!["channel", "3"], "ok channel 3\n".to_owned()),
    ] {
        let mut args = data_args(deck.path());
        args.extend(strings(&[
            "node",
            "probe",
            "--relay",
            &relay_addr,
            "--peer",
            &worker_peer,
        ]));
        args.extend(verb.iter().map(|verb| (*verb).to_owned()));
        let output = ok(&args);
        assert_eq!(output.stdout, want.as_bytes(), "case=probe_{verb:?}");
        assert!(output.stderr.is_empty(), "case=probe_stderr_{verb:?}");
    }
}

#[test]
fn help_and_version_exit_zero_with_stdout() {
    let version = ok(&strings(&["--version"]));
    assert_eq!(
        String::from_utf8(version.stdout).expect("utf8"),
        format!("lattice {}\n", env!("CARGO_PKG_VERSION")),
        "case=version_stdout"
    );
    assert!(version.stderr.is_empty(), "case=version_stderr");

    let help = ok(&strings(&["--help"]));
    assert!(
        String::from_utf8(help.stdout)
            .expect("utf8")
            .contains("--data-dir"),
        "case=help_stdout"
    );
    assert!(help.stderr.is_empty(), "case=help_stderr");
}
