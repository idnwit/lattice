//! The deck side of pairing (specs/core/01-connectivity.md, rules 5–11a; D66).
//!
//! The user pastes connect info; [`parse_connect_info`] checks it. The caller connects to the
//! worker with `lattice_conn::connect` (the one connect method; the link punches by the
//! `direct` setting), then [`pair_worker`] runs the round trip on that connection:
//! `PairRequest` out, `PairOk` in, then the save. [`PairPhase`] is the popup's state.
//!
//! No timers here: the caller passes a `PAIR_TIMEOUT` sleep, so the crate runs on any
//! executor.

use std::future::{Future, poll_fn};
use std::pin::pin;
use std::task::Poll;

use lattice_conn::Identity;
use lattice_key::NodeId;
use lattice_sync_proto::{ConnectInfo, Contact};
use lattice_transport::{CloseReason, Conn};

/// A worker the deck paired with. Its NodeId is the one its contact names, which the link and
/// TLS pinned when the deck connected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PairedWorker {
    /// The worker's address, from the connect info.
    pub contact: Contact,
    /// Its display name, from `PairOk`, cleaned (specs/core/01-connectivity.md, Data).
    pub name: String,
}

impl PairedWorker {
    /// The worker's NodeId: the node of its contact.
    pub fn id(&self) -> NodeId {
        self.contact.node()
    }
}

/// The popup's state (specs/core/01-connectivity.md, Data › Pairing states (deck popup)).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PairPhase {
    /// Paste field and `Add`.
    Idle,
    /// `pairing with worker…`.
    Dialing,
    /// Terminal: `paired · <worker name>`.
    Paired(String),
    /// The error code, with the paste field and `Add` again.
    Ended(String),
}

impl PairPhase {
    /// `Add` pressed: `Idle` or `Ended` becomes `Dialing`. False in any other state.
    pub fn begin(&mut self) -> bool {
        if matches!(self, Self::Idle | Self::Ended(_)) {
            *self = Self::Dialing;
            true
        } else {
            false
        }
    }

    /// The dial ended with the worker's name or an error code. Only `Dialing` moves.
    pub fn finish(&mut self, result: Result<String, String>) {
        if *self == Self::Dialing {
            *self = match result {
                Ok(name) => Self::Paired(name),
                Err(code) => Self::Ended(code),
            };
        }
    }
}

/// Parses pasted connect info.
///
/// # Errors
///
/// `pair.invalid_code` when the text is not connect info (rule 5).
pub fn parse_connect_info(text: &str) -> Result<ConnectInfo, &'static str> {
    ConnectInfo::decode(text).map_err(|e| e.code())
}

/// Runs the pairing round trip on `conn`, a connection to the worker `info` names, until
/// `deadline` fires (`PAIR_TIMEOUT`; rules 6–11).
///
/// Sends `PairRequest{pair_id, deck_id, name, mac}` as the first and only frame, with `deck`
/// (this deck's NodeId) as `deck_id`. On `PairOk` it saves the worker through `save` (in the
/// deck: `deck/workers`, replacing a line with the same NodeId), then closes `conn` with the
/// generic close. On any failure it closes `conn` too, and `save` runs only after `PairOk`.
///
/// # Errors
///
/// A stable code: `pair.denied` when the worker refused, `pair.timeout` past the deadline,
/// the transport's, or the one `save` returned.
pub async fn pair_worker<C: Conn>(
    conn: &C,
    info: &ConnectInfo,
    deck: NodeId,
    deck_name: &str,
    save: impl FnOnce(&PairedWorker) -> Result<(), String>,
    deadline: impl Future<Output = ()>,
) -> Result<PairedWorker, String> {
    let identity = Identity::pair(info.pair_id(), info.pair_key().clone());
    let outcome = match within(
        lattice_conn::request_pair(conn, &identity, deck, deck_name),
        deadline,
    )
    .await
    {
        None => Err("pair.timeout".to_owned()),
        Some(Err(e)) => Err(e.code().to_owned()),
        Some(Ok(name)) => {
            let worker = PairedWorker {
                contact: info.contact().clone(),
                name,
            };
            save(&worker).map(|()| worker)
        }
    };
    conn.close(CloseReason::Done);
    outcome
}

/// `work`, or `None` once `deadline` fires first. Executor-agnostic.
async fn within<T>(work: impl Future<Output = T>, deadline: impl Future<Output = ()>) -> Option<T> {
    let mut work = pin!(work);
    let mut deadline = pin!(deadline);
    poll_fn(|cx| {
        if let Poll::Ready(v) = work.as_mut().poll(cx) {
            return Poll::Ready(Some(v));
        }
        deadline.as_mut().poll(cx).map(|()| None)
    })
    .await
}

#[cfg(test)]
mod tests;
