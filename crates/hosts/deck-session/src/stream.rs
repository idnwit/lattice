//! One persistent platform stream subscription held by the session owner.

use std::task::{Context, Poll};

use lattice_reliable_contract::ReliableConn;
use lattice_rpc::RpcConn;
use lattice_sync_replica::{Phase, Replica, ReplicaConfig, ReplicaInput, ResumePoint};
use lattice_sync_state::Node;

use crate::link::LinkSlot;
use crate::task::{DeckTask, open_link};

/// Consecutive in-connection recoveries of one failed platform subscription.
///
/// Each failure already costs the owner/resync round trips of SP-67; three
/// fresh subscriptions bound a corrupt or unusable stream without freezing
/// the session forever. A connection rebuild resets the budget.
const MAX_PLATFORM_RECOVERIES: u32 = 3;

/// Replica, channel link, and model-ingestion watermark of one stream.
///
/// The replica itself owns confirmed-state retention and resume. This slot
/// only remembers which confirmed resume point the deck model has already
/// ingested, so reconnects never reapply retained state unless the owner
/// confirms a different incarnation or watermark.
pub(crate) struct StreamSlot {
    replica: Replica,
    config: fn() -> ReplicaConfig,
    link: LinkSlot,
    seen: Option<ResumePoint>,
    recoveries: u32,
}

impl StreamSlot {
    /// Opens the first channel of the configured replica and returns its driver task.
    pub(crate) fn open<C>(rpc: RpcConn<C>, config: fn() -> ReplicaConfig) -> (Self, DeckTask)
    where
        C: ReliableConn + Sync + 'static,
    {
        let (link, task) = open_link(rpc);
        (
            Self {
                replica: fresh_replica(config),
                config,
                link,
                seen: None,
                recoveries: 0,
            },
            task,
        )
    }

    /// Moves the subscription to a new connection's `link`, keeping the
    /// replica so its next `hello` resumes from the retained watermark (RC-8).
    pub(crate) fn rebind(&mut self, link: LinkSlot) {
        if self.replica.is_failed() {
            self.replica = self.recovery_replica();
        }
        self.replica.handle(ReplicaInput::ChannelClosed);
        self.link = link;
        self.recoveries = 0;
    }

    /// Whether terminal SP-115 failure may be retried on this connection.
    pub(crate) fn needs_recovery(&self) -> bool {
        self.replica.is_failed() && self.recoveries < MAX_PLATFORM_RECOVERIES
    }

    /// Replaces a failed subscription with a fresh one seeded by the retained
    /// confirmed state and resume point, then attaches its fresh `link`.
    ///
    /// `seen` deliberately stays unchanged: when the seeded resume point is
    /// the last ingested one, retained content is not applied a second time.
    pub(crate) fn recover_failed(&mut self, link: LinkSlot) {
        debug_assert!(self.needs_recovery());
        self.replica = self.recovery_replica();
        self.link = link;
        self.recoveries = self.recoveries.saturating_add(1);
    }

    fn recovery_replica(&self) -> Replica {
        recovery_replica(
            self.config,
            self.replica.state().cloned(),
            self.replica.incarnation(),
            self.replica.watermark(),
        )
    }

    /// Resets the consecutive recovery budget after confirmed live operation.
    pub(crate) fn note_live(&mut self) {
        if self.replica.phase() == Phase::Live {
            self.recoveries = 0;
        }
    }

    /// Pumps every available frame and outbound replica action; never blocks.
    pub(crate) fn pump(&mut self) -> usize {
        self.link
            .pump_with(&mut self.replica, Replica::handle, Replica::poll_output)
    }

    /// Ready when the link can pump.
    pub(crate) fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<()> {
        self.link.poll_ready(cx)
    }

    /// Applies the newest confirmed state when its resume point was not yet
    /// ingested. `ingest` must replace atomically or fail without mutation.
    /// Returns the ingested root on success.
    pub(crate) fn sync_unseen(&mut self, ingest: impl FnOnce(&Node) -> bool) -> Option<Node> {
        let position = self.replica.resume_point();
        if self.seen == Some(position) {
            return None;
        }
        let root = self.replica.state().cloned()?;
        if !ingest(&root) {
            return None;
        }
        self.seen = Some(position);
        Some(root)
    }
}

#[expect(
    clippy::expect_used,
    reason = "the platform stream configuration constructors are fixed valid constants, so replica construction cannot fail"
)]
fn fresh_replica(config: fn() -> ReplicaConfig) -> Replica {
    Replica::new(config()).expect("platform stream constants are valid")
}

#[expect(
    clippy::expect_used,
    reason = "retained state was validated before confirmation and the platform stream constants are valid, so reseeding cannot fail"
)]
fn recovery_replica(
    config: fn() -> ReplicaConfig,
    state: Option<Node>,
    incarnation: u64,
    watermark: u64,
) -> Replica {
    match state {
        Some(state) if incarnation != 0 => {
            Replica::with_confirmed(config(), state, incarnation, watermark)
                .expect("confirmed platform state reseeds a fresh replica")
        }
        _ => fresh_replica(config),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lattice_sync_replica::{RESYNC_MAX_ATTEMPTS, ReplicaOutput};
    use lattice_sync_state::{Batch, DeltaOp, Op, Path, Registry, encode_batch, encode_node};
    use lattice_sync_wire::{SyncMessage, encode_message};

    fn config() -> ReplicaConfig {
        ReplicaConfig {
            stream: "/platform".to_owned(),
            schema_version: 1,
            registry: Registry::new(),
        }
    }

    fn slot(replica: Replica) -> StreamSlot {
        StreamSlot {
            replica,
            config,
            link: LinkSlot::Closed,
            seen: None,
            recoveries: 0,
        }
    }

    fn state_node(key: &str, text: &str) -> Node {
        let mut map = std::collections::BTreeMap::new();
        map.insert(key.to_owned(), Node::string(text));
        Node::Map(map)
    }

    fn batch(key: &str, text: &str) -> Batch {
        Batch::new(vec![DeltaOp::new(
            Path::root(),
            Op::map_set(key, Node::string(text)),
        )])
    }

    fn frame(message: &SyncMessage) -> ReplicaInput {
        ReplicaInput::Frame(encode_message(message))
    }

    fn snapshot(seq: u64, incarnation: u64, node: &Node) -> ReplicaInput {
        frame(&SyncMessage::Snapshot {
            seq,
            incarnation,
            payload: encode_node(node),
        })
    }

    fn corrupt_snapshot() -> ReplicaInput {
        frame(&SyncMessage::Snapshot {
            seq: 0,
            incarnation: 7,
            payload: vec![0xff; 4],
        })
    }

    fn delta(seq: u64, batch: &Batch) -> ReplicaInput {
        frame(&SyncMessage::Delta {
            seq,
            ops: encode_batch(batch),
        })
    }

    fn drain(replica: &mut Replica) -> Vec<ReplicaOutput> {
        let mut outputs = Vec::new();
        while let Some(output) = replica.poll_output() {
            outputs.push(output);
        }
        outputs
    }

    fn fail_replica(replica: &mut Replica) {
        replica.handle(ReplicaInput::ChannelOpened);
        drain(replica);
        replica.handle(snapshot(0, 7, &Node::Map(Default::default())));
        replica.handle(delta(1, &batch("kept", "state")));
        assert_eq!(replica.watermark(), 1);
        replica.handle(delta(3, &batch("gap", "state")));
        drain(replica);
        for _ in 2..=RESYNC_MAX_ATTEMPTS {
            replica.handle(corrupt_snapshot());
            drain(replica);
        }
        replica.handle(corrupt_snapshot());
        assert_eq!(drain(replica), vec![ReplicaOutput::Failed]);
        assert!(replica.is_failed());
    }

    fn failed_slot() -> StreamSlot {
        let mut replica = fresh_replica(config);
        fail_replica(&mut replica);
        let mut slot = slot(replica);
        slot.seen = Some(slot.replica.resume_point());
        slot
    }

    #[test]
    fn a_failed_platform_subscription_retries_with_retained_state_and_watermark() {
        let mut slot = failed_slot();
        let resume = slot.replica.resume_point();
        assert_eq!(
            resume,
            ResumePoint {
                incarnation: 7,
                watermark: 1
            }
        );
        assert!(slot.needs_recovery());

        slot.recover_failed(LinkSlot::Closed);
        assert!(!slot.replica.is_failed(), "case=fresh_subscription");
        assert_eq!(slot.replica.state(), Some(&state_node("kept", "state")));
        assert_eq!(slot.replica.resume_point(), resume);
        assert_eq!(slot.seen, Some(resume), "case=no_duplicate_ingest");
        assert_eq!(slot.recoveries, 1);

        slot.replica.handle(ReplicaInput::ChannelOpened);
        let output = slot.replica.poll_output();
        let Some(ReplicaOutput::Send(SyncMessage::Hello {
            incarnation,
            last_seq,
            ..
        })) = output
        else {
            panic!("recovery hello missing");
        };
        assert_eq!((incarnation, last_seq), (7, 1), "case=resume_hello");

        slot.replica.handle(delta(2, &batch("new", "state")));
        slot.note_live();
        assert_eq!(slot.recoveries, 0, "case=live_resets_budget");
    }

    #[test]
    fn recovery_is_bounded_on_one_connection_and_reset_by_rebind() {
        let mut slot = failed_slot();
        for _ in 0..MAX_PLATFORM_RECOVERIES {
            assert!(slot.needs_recovery());
            slot.recover_failed(LinkSlot::Closed);
            fail_replica(&mut slot.replica);
        }
        assert_eq!(slot.recoveries, MAX_PLATFORM_RECOVERIES);
        assert!(!slot.needs_recovery(), "case=in_connection_budget");

        slot.rebind(LinkSlot::Closed);
        assert!(!slot.replica.is_failed(), "case=rebind_replaces_failed");
        assert_eq!(slot.recoveries, 0, "case=rebind_resets_budget");
        assert_eq!(slot.replica.resume_point().watermark, 1);
    }

    #[test]
    fn recovery_without_confirmed_state_starts_at_the_zero_watermark() {
        let replica = recovery_replica(config, None, 0, 0);
        assert_eq!(
            replica.resume_point(),
            ResumePoint {
                incarnation: 0,
                watermark: 0
            }
        );
        assert!(replica.state().is_none());
    }
}
