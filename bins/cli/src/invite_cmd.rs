//! `lattice pair`: opens an invite on the running worker through its control
//! socket, prints the payload, and waits for the deck (PAIR-60, PAIR-74).
//! Leaving, by Ctrl-C too, closes the socket and with it the invite.

use crate::error::CliError;
use crate::output::Output;
use crate::pairing_cmd::pair_data_dir;
use lattice_node::{ControlClient, ControlError};
use lattice_pairing::{Role, load_config};
use std::io::Write;
use std::path::PathBuf;
use std::time::Duration;

/// How long the worker takes to open an invite.
const OPEN_TIMEOUT: Duration = Duration::from_secs(10);

/// Longer than `PAIR_INVITE_TTL`, so the worker ends the wait, not this.
const RESULT_TIMEOUT: Duration = Duration::from_secs(330);

pub(crate) fn run(data_dir: Option<PathBuf>) -> Result<Output, CliError> {
    let data_dir = pair_data_dir(data_dir)?;
    let config = load_config(&data_dir).map_err(|error| CliError::pairing(&error))?;
    if config.role() != Role::Worker {
        return Err(not_running());
    }
    let mut client = ControlClient::connect(&data_dir)
        .map_err(|error| control(&error))?
        .ok_or_else(not_running)?;
    client.send("invite", "").map_err(|error| control(&error))?;
    let answer = client.line(OPEN_TIMEOUT).map_err(|error| control(&error))?;
    let Some(payload) = answer.strip_prefix("ok ") else {
        return Err(failure(&answer));
    };
    print(&mut std::io::stdout().lock(), payload)?;
    print(
        &mut std::io::stderr().lock(),
        "Paste this into Add worker on the deck. Waiting up to 5 minutes. Ctrl-C cancels.",
    )?;
    let answer = client
        .line(RESULT_TIMEOUT)
        .map_err(|error| control(&error))?;
    let paired = paired_line(&answer).ok_or_else(|| failure(&answer))?;
    print(&mut std::io::stderr().lock(), &paired)?;
    Ok(Output::none())
}

fn print(stream: &mut impl Write, line: &str) -> Result<(), CliError> {
    writeln!(stream, "{line}")
        .and_then(|()| stream.flush())
        .map_err(|_| CliError::io("writing the output failed"))
}

/// `paired <peer_id> <name>` as the text for the user.
fn paired_line(answer: &str) -> Option<String> {
    let (peer, name) = answer.strip_prefix("paired ")?.split_once(' ')?;
    let short = peer.get(..8)?;
    let name = if name.is_empty() {
        "an unnamed deck"
    } else {
        name
    };
    Some(format!("paired with {name} ({short})"))
}

/// The class of an answer that is not a success.
fn failure(answer: &str) -> CliError {
    match answer {
        "replaced" => CliError::node("pair.timeout", "a newer invite replaced this one"),
        "error pair.timeout" => CliError::node("pair.timeout", "no deck paired in time"),
        "error config.io" => CliError::node("config.io", "the worker could not save the deck"),
        "error node.not_running" => not_running(),
        "error node.closed" => CliError::node("node.not_running", "the worker stopped"),
        "error identity.io" => CliError::node("identity.io", "the worker cannot read its key"),
        "error identity.corrupt" => {
            CliError::node("identity.corrupt", "the worker's key file is corrupt")
        }
        "error config.parse" => CliError::node("config.parse", "the worker's config is invalid"),
        other => CliError::protocol(format!("unexpected answer from the worker: {other}")),
    }
}

fn not_running() -> CliError {
    CliError::node("node.not_running", "no worker runs for this data dir")
}

fn control(error: &ControlError) -> CliError {
    CliError::node(error.code(), error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_become_text_and_stable_classes() {
        let id = "ab".repeat(32);
        assert_eq!(
            paired_line(&format!("paired {id} work laptop")).as_deref(),
            Some("paired with work laptop (abababab)")
        );
        assert_eq!(
            paired_line(&format!("paired {id} ")).as_deref(),
            Some("paired with an unnamed deck (abababab)")
        );
        assert_eq!(paired_line("error pair.timeout"), None);
        for (answer, code) in [
            ("replaced", "pair.timeout"),
            ("error pair.timeout", "pair.timeout"),
            ("error config.io", "config.io"),
            ("error node.closed", "node.not_running"),
            ("error whatever", "cli.protocol"),
        ] {
            assert_eq!(failure(answer).code(), code, "case={answer}");
        }
    }
}
