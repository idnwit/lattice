//! `lattice pair` against a fake `latticed` socket (specs/core/01-connectivity.md, CLI rules 1–2;
//! specs/core/00-system-model.md, Messages).

// Inside a `cfg(test)` module so the helpers get the test lint allowances (clippy.toml).
#[cfg(test)]
mod pair {
    use std::io::{Read, Write};
    use std::os::unix::net::UnixListener;
    use std::path::PathBuf;
    use std::process::{Command, Output};

    use lattice_control::{Incoming, Reply, Request, RequestReader, SOCKET_FILE, encode_reply};

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ltpair-{name}-{}", std::process::id()));
        drop(std::fs::remove_dir_all(&dir));
        std::fs::create_dir_all(dir.join("worker")).unwrap();
        dir
    }

    fn lattice(dir: &std::path::Path, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_lattice"))
            .args(args)
            .env("LATTICE_DATA_DIR", dir)
            .output()
            .unwrap()
    }

    fn stdout(out: &Output) -> String {
        String::from_utf8_lossy(&out.stdout).into_owned()
    }

    fn stderr(out: &Output) -> String {
        String::from_utf8_lossy(&out.stderr).into_owned()
    }

    /// A fake `latticed`: answers the one request with `reply`; returns what it read.
    fn fake_daemon(dir: &std::path::Path, reply: Reply) -> std::thread::JoinHandle<Request> {
        let listener = UnixListener::bind(dir.join("worker").join(SOCKET_FILE)).unwrap();
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut reader = RequestReader::new();
            let mut buf = [0u8; 4096];
            let request = loop {
                if let Some(Incoming::Request(req)) = reader.next().unwrap() {
                    break req;
                }
                let n = stream.read(&mut buf).unwrap();
                reader.push(&buf[..n]);
            };
            let mut out = Vec::new();
            encode_reply(&reply, &mut out).unwrap();
            stream.write_all(&out).unwrap();
            request
        })
    }

    /// CLI rule 1: the connect info goes to stdout, the exit is 0, and `--name` is sent.
    #[test]
    fn pair_prints_the_connect_info_and_exits() {
        let dir = scratch("ok");
        let daemon = fake_daemon(
            &dir,
            Reply::Connect {
                info: "mzxw6ytb".to_owned(),
            },
        );
        let out = lattice(&dir, &["pair", "--name", "ci-box"]);
        assert!(out.status.success(), "{}", stderr(&out));
        assert_eq!(stdout(&out), "mzxw6ytb\n");
        assert_eq!(
            daemon.join().unwrap(),
            Request::Pair {
                name: Some("ci-box".to_owned())
            }
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// CLI rule 2: `Failed{code}` prints the code and its hint on stderr, exit 1, and nothing
    /// on stdout.
    #[test]
    fn a_failed_reply_prints_its_code_and_exits_1() {
        let dir = scratch("fail");
        let daemon = fake_daemon(&dir, Reply::failed("relay.timeout"));
        let out = lattice(&dir, &["pair"]);
        daemon.join().unwrap();
        assert_eq!(out.status.code(), Some(1));
        assert!(
            stderr(&out).starts_with("error: relay.timeout:"),
            "{}",
            stderr(&out)
        );
        assert_eq!(stdout(&out), "");
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// CLI rule 2: no daemon is `worker.not_running`.
    #[test]
    fn no_running_latticed_fails_with_not_running() {
        let dir = scratch("down");
        let out = lattice(&dir, &["pair"]);
        assert_eq!(out.status.code(), Some(1));
        assert!(
            stderr(&out).contains("worker.not_running"),
            "{}",
            stderr(&out)
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// An unknown command is rejected.
    #[test]
    fn an_unknown_command_is_rejected() {
        let dir = scratch("unknown");
        let out = lattice(&dir, &["no-such-command"]);
        assert!(!out.status.success());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
