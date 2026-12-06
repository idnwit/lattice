//! `lattice pair` (specs/core/01-connectivity.md, CLI rules 1–2; D66).
//!
//! One `Pair` goes to `latticed`, which opens a pairing and answers connect info. The CLI
//! prints it on stdout and exits. The connect info holds the pair-key: it is printed only
//! there, never logged. The pairing stays open until its TTL, whatever the CLI does.

use std::path::Path;

use lattice_control::{Reply, Request, SOCKET_FILE};

/// Sends `Pair` and prints the connect info. Exits 1 on a failure code.
pub(crate) async fn run(name: Option<String>, data_dir: &Path) -> anyhow::Result<()> {
    let socket = data_dir.join("worker").join(SOCKET_FILE);
    match crate::config::ask(&socket, &Request::Pair { name }).await? {
        None => Err(fail("worker.not_running")),
        Some(Reply::Connect { info }) => {
            println!("{info}");
            Ok(())
        }
        Some(Reply::Failed { code }) => Err(fail(&code)),
        Some(Reply::Config { .. }) => Err(fail("control.malformed")),
    }
}

/// `<code>: <hint>` (CLI table).
fn fail(code: &str) -> anyhow::Error {
    anyhow::anyhow!("{code}: {}", hint(code))
}

/// The hint the CLI prints with a failure code.
fn hint(code: &str) -> &'static str {
    match code {
        "pair.timeout" => "latticed did not get ready in time; try again",
        "worker.not_running" => "latticed is not running; start it, then run the command again",
        _ => "no pairing opened",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_failure_prints_its_code_first() {
        for code in ["pair.timeout", "relay.timeout", "worker.not_running"] {
            assert!(fail(code).to_string().starts_with(code), "case={code}");
        }
    }
}
