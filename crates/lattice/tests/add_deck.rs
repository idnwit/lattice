//! `lattice add-deck` failures without a deck (specs/01-pairing.md, CLI rules 1–3).

// Inside a `cfg(test)` module so the helpers get the test lint allowances (clippy.toml).
#[cfg(test)]
mod add_deck {
    use std::io::Write;
    use std::process::{Command, Output, Stdio};

    /// Runs `lattice add-deck` on a fresh data dir with `stdin` piped in.
    fn add_deck(name: &str, stdin: &str) -> Output {
        let dir = std::env::temp_dir().join(format!("ltadd-{name}-{}", std::process::id()));
        drop(std::fs::remove_dir_all(&dir));
        std::fs::create_dir_all(&dir).unwrap();
        let mut child = Command::new(env!("CARGO_BIN_EXE_lattice"))
            .arg("add-deck")
            .env("LATTICE_DATA_DIR", &dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut pipe = child.stdin.take().unwrap();
        pipe.write_all(stdin.as_bytes()).unwrap();
        drop(pipe);
        let out = child.wait_with_output().unwrap();
        std::fs::remove_dir_all(dir).unwrap();
        out
    }

    fn stderr(out: &Output) -> String {
        String::from_utf8_lossy(&out.stderr).into_owned()
    }

    #[test]
    fn a_malformed_code_fails_with_invalid_code() {
        let out = add_deck("bad", "lattice1:!!\n");
        assert_eq!(out.status.code(), Some(1));
        assert!(
            stderr(&out).contains("pair.invalid_code"),
            "{}",
            stderr(&out)
        );
        assert!(
            !stderr(&out).contains("lattice1:!!"),
            "the code is never printed"
        );
    }

    #[test]
    fn no_running_latticed_fails_with_not_running() {
        // A well-formed code: deck id and secret are arbitrary, the contact is direct.
        let code = valid_code();
        let out = add_deck("down", &format!("{code}\n"));
        assert_eq!(out.status.code(), Some(1));
        assert!(
            stderr(&out).contains("worker.not_running"),
            "{}",
            stderr(&out)
        );
    }

    #[test]
    fn the_code_is_never_an_argument() {
        let out = Command::new(env!("CARGO_BIN_EXE_lattice"))
            .args(["add-deck", "lattice1:abc"])
            .output()
            .unwrap();
        assert!(!out.status.success(), "a code in argv is refused");
    }

    fn valid_code() -> String {
        use lattice_sync_proto::{Contact, Invite, PairSecret};
        let deck = lattice_key::NodeKey::from_secret(lattice_key::SecretKeyBytes::new([4; 32]));
        let contact = Contact::Direct("127.0.0.1:9".parse().unwrap());
        Invite::new(deck.node_id(), contact, PairSecret::new([1; 32])).encode()
    }
}
