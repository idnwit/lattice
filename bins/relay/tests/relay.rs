//! The `lattice-relay` process: command line, exit behavior, logs, and forwarding between two
//! authenticated nodes (docs/specs/operations/04-relay.md). Unix only: signals come from `kill`.
#![cfg(unix)]
#![expect(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test failures are explicit harness failures"
)]

use lattice_identity::NodeKey;
use lattice_link_crypto::sign_relay_proof;
use lattice_relay_proto::{RelayFrame, worker_tag};
use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::path::Path;
use std::process::{Child, ChildStdout, Command, ExitStatus, Output, Stdio};
use std::sync::mpsc::{Receiver, sync_channel};
use std::time::{Duration, Instant};

const BIN: &str = env!("CARGO_BIN_EXE_lattice-relay");
const WAIT: Duration = Duration::from_secs(10);
const PAYLOAD_MARKER: &[u8] = b"secret-payload-marker";

type Peer = lattice_link_contract::NodeId;

fn run(args: &[&str]) -> Output {
    Command::new(BIN)
        .args(args)
        .output()
        .expect("run lattice-relay")
}

fn assert_failure(output: &Output, code: &str, case: &str) {
    assert!(!output.status.success(), "case={case}_nonzero");
    let stderr = String::from_utf8(output.stderr.clone()).unwrap();
    assert!(
        stderr.starts_with(&format!("{code}: ")),
        "case={case} stderr={stderr:?}"
    );
    assert!(stderr.ends_with('\n'), "case={case}_lf");
    assert_eq!(stderr.lines().count(), 1, "case={case}_one_line");
}

fn loopback(port: u16) -> SocketAddr {
    SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port)
}

fn free_port() -> u16 {
    UdpSocket::bind(loopback(0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

/// A running relay, killed on drop so a failed test leaves no process behind.
struct Relay {
    child: Child,
    addr: SocketAddr,
}

impl Relay {
    fn spawn(log_dir: Option<&Path>) -> Self {
        Self::spawn_with(log_dir, &[])
    }

    fn spawn_with(log_dir: Option<&Path>, extra: &[&str]) -> Self {
        let addr = loopback(free_port());
        let listen = addr.to_string();
        let mut command = Command::new(BIN);
        command.args(["--listen", &listen]).args(extra);
        if let Some(dir) = log_dir {
            command.arg("--log-dir").arg(dir);
        }
        let child = command
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn lattice-relay");
        Self { child, addr }
    }

    fn signal(&self, name: &str) {
        let status = Command::new("kill")
            .args([&format!("-{name}"), &self.child.id().to_string()])
            .status()
            .unwrap();
        assert!(status.success(), "case=kill_{name}");
    }

    fn wait(&mut self) -> ExitStatus {
        let deadline = Instant::now() + WAIT;
        loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                return status;
            }
            assert!(Instant::now() < deadline, "case=relay_exits_in_time");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn stderr(&mut self) -> String {
        let mut text = String::new();
        self.child
            .stderr
            .take()
            .unwrap()
            .read_to_string(&mut text)
            .unwrap();
        text
    }
}

impl Drop for Relay {
    fn drop(&mut self) {
        // Err: the child already exited; there is nothing left to kill.
        self.child.kill().ok();
        self.child.wait().ok();
    }
}

/// Reads stdout lines on a thread so a silent relay fails the test instead of hanging it.
fn stdout_lines(stdout: ChildStdout) -> Receiver<String> {
    let (tx, rx) = sync_channel(64);
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines() {
            let Ok(line) = line else { return };
            if tx.send(line).is_err() {
                return;
            }
        }
    });
    rx
}

fn message(line: &str) -> String {
    let value: serde_json::Value = serde_json::from_str(line).expect("one JSON object per line");
    for key in ["timestamp", "level", "target", "fields"] {
        assert!(value.get(key).is_some(), "case=lg_6_{key} line={line}");
    }
    value["fields"]["message"]
        .as_str()
        .unwrap_or_default()
        .to_owned()
}

fn wait_for_line(lines: &Receiver<String>, want: &str) -> Vec<String> {
    let mut seen = Vec::new();
    let deadline = Instant::now() + WAIT;
    while let Some(left) = deadline.checked_duration_since(Instant::now()) {
        let Ok(line) = lines.recv_timeout(left) else {
            break;
        };
        let done = message(&line) == want;
        seen.push(line);
        if done {
            return seen;
        }
    }
    panic!("no {want:?} line; saw {seen:?}");
}

fn wait_for_file_line(path: &Path, want: &str) -> String {
    let deadline = Instant::now() + WAIT;
    loop {
        let text = std::fs::read_to_string(path).unwrap_or_default();
        if text.lines().any(|line| message(line) == want) {
            return text;
        }
        assert!(Instant::now() < deadline, "case=log_line_{want}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn version_and_help_print_and_exit_zero() {
    let output = run(&["--version"]);
    assert!(output.status.success(), "case=exit_zero");
    let want = format!("lattice-relay {}\n", env!("CARGO_PKG_VERSION"));
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        want,
        "case=iu_13"
    );
    assert!(output.stderr.is_empty(), "case=no_stderr");

    let help = run(&["--help"]);
    assert!(help.status.success(), "case=help_exit_zero");
    assert!(
        String::from_utf8(help.stdout)
            .expect("utf8")
            .contains("--listen"),
        "case=help_stdout"
    );
    assert!(help.stderr.is_empty(), "case=help_no_stderr");
}

#[test]
fn argument_errors_exit_nonzero_with_relay_usage() {
    let cases: &[(&str, &[&str])] = &[
        ("rb_2_missing_listen", &[]),
        ("rb_1_dns_name", &["--listen", "localhost:7000"]),
        ("rb_1_zero_port", &["--listen", "127.0.0.1:0"]),
        (
            "unknown_flag",
            &["--listen", "127.0.0.1:7000", "--data-dir", "x"],
        ),
    ];
    for (case, args) in cases {
        let output = run(args);
        assert_failure(&output, "relay.usage", case);
        assert!(output.stdout.is_empty(), "case={case}_no_stdout");
    }
}

#[test]
fn a_taken_listen_port_is_relay_bind() {
    let holder = UdpSocket::bind(loopback(0)).unwrap();
    let listen = holder.local_addr().unwrap().to_string();
    let logs = tempfile::tempdir().unwrap();
    let dir = logs.path().join("logs");
    let output = Command::new(BIN)
        .args(["--listen", &listen, "--log-dir"])
        .arg(&dir)
        .output()
        .unwrap();
    assert_failure(&output, "relay.bind", "bind_conflict");
    // RB-17: the fatal failure is logged at INFO or above.
    let text = std::fs::read_to_string(dir.join("lattice-relay.jsonl")).unwrap();
    assert!(
        text.contains("\"ERROR\""),
        "case=rb_17_fatal_logged text={text}"
    );
}

#[test]
fn an_unusable_log_dir_at_start_is_relay_io() {
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("not-a-dir");
    std::fs::write(&file, b"x").unwrap();
    let listen = loopback(free_port()).to_string();
    let output = Command::new(BIN)
        .args(["--listen", &listen, "--log-dir"])
        .arg(&file)
        .output()
        .unwrap();
    assert_failure(&output, "relay.io", "rb_19_file_as_dir");

    let real = root.path().join("real");
    std::fs::create_dir(&real).unwrap();
    let link = root.path().join("link");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let output = Command::new(BIN)
        .args(["--listen", &listen, "--log-dir"])
        .arg(&link)
        .output()
        .unwrap();
    assert_failure(&output, "relay.io", "rb_19_lg_18_symlink");
}

#[test]
fn sigterm_with_log_dir_exits_zero_after_logging_stop_and_prints_nothing() {
    let logs = tempfile::tempdir().unwrap();
    let dir = logs.path().join("logs");
    let mut relay = Relay::spawn(Some(&dir));
    let file = dir.join("lattice-relay.jsonl");
    wait_for_file_line(&file, "relay started");
    relay.signal("TERM");
    assert!(relay.wait().success(), "case=rb_15_exit_zero");
    let mut stdout = Vec::new();
    relay
        .child
        .stdout
        .take()
        .unwrap()
        .read_to_end(&mut stdout)
        .unwrap();
    assert!(stdout.is_empty(), "case=rb_16_no_stdout");
    assert_eq!(relay.stderr(), "", "case=no_exit_line");
    wait_for_file_line(&file, "relay stopped");
}

#[test]
fn sigint_without_log_dir_writes_json_lines_to_stdout_and_exits_zero() {
    let mut relay = Relay::spawn(None);
    let lines = stdout_lines(relay.child.stdout.take().unwrap());
    wait_for_line(&lines, "relay started");
    relay.signal("INT");
    assert!(relay.wait().success(), "case=rb_15_exit_zero");
    wait_for_line(&lines, "relay stopped");
    assert_eq!(relay.stderr(), "", "case=rb_4_stderr_only_exit_lines");
}

fn exchange(socket: &UdpSocket, relay: SocketAddr, frame: &RelayFrame<Peer>) -> RelayFrame<Peer> {
    socket.send_to(&frame.encode(), relay).unwrap();
    recv(socket)
}

fn recv(socket: &UdpSocket) -> RelayFrame<Peer> {
    let mut buf = vec![0; 65_535];
    let (len, _) = socket.recv_from(&mut buf).expect("relay reply in time");
    RelayFrame::decode(&buf[..len]).unwrap()
}

/// Registers `key` with a real ed25519 proof (CX-12).
fn register(socket: &UdpSocket, relay: SocketAddr, key: &NodeKey) {
    let peer = key.node_id();
    let blank = RelayFrame::Register {
        peer,
        nonce: [0; 32],
        signature: [0; 64],
    };
    let RelayFrame::Challenge { nonce, .. } = exchange(socket, relay, &blank) else {
        panic!("expected a challenge");
    };
    let signed = RelayFrame::Register {
        peer,
        nonce,
        signature: sign_relay_proof(key, &nonce),
    };
    assert!(
        matches!(
            exchange(socket, relay, &signed),
            RelayFrame::Challenge { .. }
        ),
        "case=cx_5_answered"
    );
}

fn node_socket() -> UdpSocket {
    let socket = UdpSocket::bind(loopback(0)).unwrap();
    socket.set_read_timeout(Some(WAIT)).unwrap();
    socket
}

#[test]
fn the_relay_forwards_between_a_client_and_an_authenticated_worker() {
    let mut relay = Relay::spawn(None);
    let lines = stdout_lines(relay.child.stdout.take().unwrap());
    wait_for_line(&lines, "relay started");
    let key = NodeKey::from_seed([2; 32]);
    let (client, worker) = (node_socket(), node_socket());
    register(&worker, relay.addr, &key);

    let payload = bytes::Bytes::from_static(PAYLOAD_MARKER);
    let tag = worker_tag(key.node_id().as_ref());
    let up = RelayFrame::<Peer>::ByWorker {
        tag,
        payload: payload.clone(),
    };
    client.send_to(&up.encode(), relay.addr).unwrap();
    let client_addr = client.local_addr().unwrap();
    assert_eq!(
        recv(&worker),
        RelayFrame::ByClient {
            client: client_addr,
            payload: payload.clone()
        },
        "case=by_client"
    );
    let down = RelayFrame::<Peer>::ByClient {
        client: client_addr,
        payload: payload.clone(),
    };
    worker.send_to(&down.encode(), relay.addr).unwrap();
    assert_eq!(
        recv(&client),
        RelayFrame::ByWorker { tag, payload },
        "case=by_worker"
    );

    relay.signal("TERM");
    assert!(relay.wait().success(), "case=rb_15_exit_zero");
    let rest = wait_for_line(&lines, "relay stopped");
    let marker = String::from_utf8_lossy(PAYLOAD_MARKER);
    assert!(
        rest.iter().all(|line| !line.contains(&*marker)),
        "case=lg_15_no_payload"
    );
}

#[test]
fn a_log_write_failure_after_start_never_stops_the_relay() {
    let mut relay = Relay::spawn(None);
    let mut stdout = BufReader::new(relay.child.stdout.take().unwrap());
    let mut first = String::new();
    stdout.read_line(&mut first).unwrap();
    assert_eq!(message(&first), "relay started", "case=started");
    // Closing the read end makes every later stdout log write fail (EPIPE).
    drop(stdout);
    let socket = node_socket();
    register(&socket, relay.addr, &NodeKey::from_seed([3; 32]));
    relay.signal("TERM");
    // The stop lines fail to write; the relay still stops cleanly (RB-20, LG-13).
    assert!(relay.wait().success(), "case=rb_20_exit_zero");
    let stderr = relay.stderr();
    assert!(
        stderr.contains("log write failed"),
        "case=reported stderr={stderr:?}"
    );
    assert!(
        !stderr.contains("relay."),
        "case=no_exit_line stderr={stderr:?}"
    );
}

fn free_tcp() -> SocketAddr {
    TcpListener::bind(loopback(0))
        .unwrap()
        .local_addr()
        .unwrap()
}

fn http(status: SocketAddr, request: &str) -> String {
    let mut stream = TcpStream::connect(status).expect("connect to the status page");
    stream.set_read_timeout(Some(WAIT)).unwrap();
    let head = format!("{request} HTTP/1.1\r\nHost: relay\r\nConnection: close\r\n\r\n");
    stream.write_all(head.as_bytes()).unwrap();
    let mut text = String::new();
    // `Connection: close` ends the read without waiting for a keep-alive timeout.
    stream.read_to_string(&mut text).expect("whole answer");
    text
}

#[test]
fn the_status_page_lists_workers_and_their_clients() {
    let status = free_tcp();
    let mut relay = Relay::spawn_with(None, &["--status", &status.to_string()]);
    let lines = stdout_lines(relay.child.stdout.take().unwrap());
    wait_for_line(&lines, "relay started");
    let key = NodeKey::from_seed([2; 32]);
    let (client, worker) = (node_socket(), node_socket());
    register(&worker, relay.addr, &key);
    let up = RelayFrame::<Peer>::ByWorker {
        tag: worker_tag(key.node_id().as_ref()),
        payload: bytes::Bytes::from_static(PAYLOAD_MARKER),
    };
    client.send_to(&up.encode(), relay.addr).unwrap();
    recv(&worker);

    let page = http(status, "GET /");
    assert!(page.starts_with("HTTP/1.1 200"), "case=ok page={page}");
    let peer = key.node_id().to_hex();
    let row = |id: &str, address: &UdpSocket, sent: u32, received: u32| {
        format!(
            "{id}</td><td class=\"id\">{}</td><td>udp</td><td class=\"n\">{sent}</td><td class=\"n\">{received}</td>",
            address.local_addr().unwrap()
        )
    };
    assert!(
        page.contains(&row(&peer, &worker, 0, 1)),
        "case=worker {page}"
    );
    assert!(
        page.contains(&row("client", &client, 1, 0)),
        "case=client {page}"
    );
    assert!(!page.contains("<script"), "case=rb_27_no_script");
    assert!(!page.contains(&*String::from_utf8_lossy(PAYLOAD_MARKER)));

    assert!(http(status, "GET /other").starts_with("HTTP/1.1 404"));
    assert!(http(status, "POST /").starts_with("HTTP/1.1 405"));
    relay.signal("TERM");
    assert!(relay.wait().success(), "case=stops_with_a_page");
}

#[test]
fn silent_http_clients_are_bounded_and_never_delay_forwarding() {
    let status = free_tcp();
    let mut relay = Relay::spawn_with(None, &["--status", &status.to_string()]);
    let lines = stdout_lines(relay.child.stdout.take().unwrap());
    wait_for_line(&lines, "relay started");
    let held: Vec<TcpStream> = (0..32)
        .map(|_| TcpStream::connect(status).expect("held connection"))
        .collect();
    let mut extra = TcpStream::connect(status).unwrap();
    extra.set_read_timeout(Some(WAIT)).unwrap();
    // RB-31: a further connection is closed, not queued.
    assert_eq!(extra.read(&mut [0; 1]).unwrap_or(0), 0, "case=closed");
    register(&node_socket(), relay.addr, &NodeKey::from_seed([3; 32]));
    drop(held);
}

#[test]
fn a_taken_status_port_is_relay_bind_and_no_flag_opens_no_port() {
    let holder = TcpListener::bind(loopback(0)).unwrap();
    let listen = loopback(free_port()).to_string();
    let status = holder.local_addr().unwrap().to_string();
    let output = run(&["--listen", &listen, "--status", &status]);
    assert_failure(&output, "relay.bind", "status_conflict");
}
