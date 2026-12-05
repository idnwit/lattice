//! Resubscribing a link that just opened (specs/core/01-connectivity.md, Reconnect rule 11). It
//! needs only the link, not [`crate::instances::Instances`], so the link task keeps serving
//! commands under the dial's deadline meanwhile (10-netcore.md › Link, rule 6).

use lattice_app::{AppsAction, InstanceId};
use lattice_deck_core::WorkerLink;
use lattice_quic::QuicConn;
use lattice_sync_proto::StreamId;

/// Subscribes to `worker/apps`, resubscribes each `held` instance at the version it holds,
/// and sends the `closes` that waited for a link. `Err` is a code.
pub(crate) async fn resubscribe(
    link: &mut WorkerLink<QuicConn>,
    held: &[(u64, Option<u64>)],
    closes: &[u64],
) -> Result<(), String> {
    link.subscribe(stream("worker/apps")?).await.map_err(code)?;
    for (iid, version) in held {
        let s = stream(&format!("inst/{iid}/state"))?;
        link.subscribe_at(s, *version).await.map_err(code)?;
    }
    for iid in closes {
        let close = AppsAction::Close {
            iid: InstanceId::from_raw(*iid),
        };
        link.apps_action(close).await.map_err(code)?;
    }
    Ok(())
}

/// A stream id from its text; `deck.stream_id` when it is not one.
pub(crate) fn stream(text: &str) -> Result<StreamId, String> {
    text.parse().map_err(|_| "deck.stream_id".to_owned())
}

/// The stable code of a link error.
pub(crate) fn code(e: lattice_deck_core::DeckError) -> String {
    e.code().to_owned()
}
