//! `lattice add-deck` (specs/01-pairing.md, CLI rules 1–3).
//!
//! The code is a secret: it is read from stdin only, never from `argv` (`ps` shows argv),
//! and never printed or logged. One `AddDeck` goes to `latticed`, which pairs (D53).

use std::io::{BufRead, IsTerminal, Read, Write};
use std::path::Path;

use anyhow::Context;
use lattice_control::{Reply, Request, SOCKET_FILE};
use lattice_sync_proto::{INVITE_CODE_MAX, Invite, short_id};

/// Bytes read from stdin: one code line, with room for its newline.
const LINE_MAX: u64 = INVITE_CODE_MAX as u64 + 2;

/// Reads the code, sends `AddDeck`, and prints the outcome. Exits 1 on a failure code.
pub(crate) async fn run(name: Option<String>, data_dir: &Path) -> anyhow::Result<()> {
    let code = tokio::task::spawn_blocking(read_code)
        .await
        .context("read stdin")??;
    let invite = Invite::decode(&code).map_err(|e| fail(e.code()))?;
    println!(
        "pairing with deck {} via {}…",
        short_id(&invite.deck()),
        invite.contact().ui(&invite.deck())
    );
    let socket = data_dir.join("worker").join(SOCKET_FILE);
    let req = Request::AddDeck { code, name };
    match crate::config::ask(&socket, &req).await? {
        None => Err(fail("worker.not_running")),
        Some(Reply::Paired {
            deck,
            name,
            contact,
        }) => {
            println!("paired with deck \"{name}\" at {}", contact.ui(&deck));
            Ok(())
        }
        Some(Reply::Failed { code }) => Err(fail(&code)),
        Some(Reply::Config { .. }) => Err(fail("control.malformed")),
    }
}

/// The first line of stdin; on a tty, after the prompt `Invite code:` (CLI rule 1).
fn read_code() -> anyhow::Result<String> {
    let stdin = std::io::stdin();
    if stdin.is_terminal() {
        print!("Invite code: ");
        std::io::stdout().flush().context("prompt")?;
    }
    let mut line = String::new();
    stdin
        .lock()
        .take(LINE_MAX)
        .read_line(&mut line)
        .context("read the invite code from stdin")?;
    let code = line.trim();
    anyhow::ensure!(!code.is_empty(), "pair.invalid_code: no code on stdin");
    Ok(code.to_owned())
}

/// `<code>: <hint>` (CLI table).
fn fail(code: &str) -> anyhow::Error {
    anyhow::anyhow!("{code}: {}", hint(code))
}

/// The hint the CLI prints with a failure code.
fn hint(code: &str) -> &'static str {
    match code {
        "pair.invalid_code" => "not a lattice1: code, or malformed; copy it again",
        "pair.denied" => {
            "the deck refused: wrong secret, used, expired, replaced, or no invite open; make a new invite"
        }
        "pair.timeout" => "no answer from the deck in time",
        "worker.not_running" => "latticed is not running; start it, then run the command again",
        _ => "pairing failed",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_failure_prints_its_code_first() {
        for code in ["pair.invalid_code", "pair.denied", "relay.timeout"] {
            assert!(fail(code).to_string().starts_with(code), "case={code}");
        }
    }
}
