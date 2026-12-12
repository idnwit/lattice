use std::collections::VecDeque;

use lattice_sync_state::{Node, Registry, apply_batch, decode_batch, decode_node, validate_tree};
use lattice_sync_wire::{SyncMessage, decode_message, validate_stream_name};

use crate::error::ReplicaError;
use crate::types::{Phase, ReplicaConfig, ReplicaInput, ReplicaOutput, ResumePoint};
use crate::{MAX_SNAPSHOT_BYTES, RESYNC_MAX_ATTEMPTS};

/// Sans-IO deterministic replica engine of one persistent stream
/// subscription.
///
/// The engine survives individual channels: confirmed state, incarnation,
/// and watermark are retained across closes, resets, and failures and are
/// echoed in the `hello` of every fresh channel for journal resume (SP-72).
/// It owns no socket, task, clock, or randomness; all ordering derives from
/// input order.
///
/// Resync exhaustion is terminal (SP-115): once failed, the engine ignores
/// every further [`ReplicaInput::ChannelOpened`] — recovery is constructing
/// a fresh subscription (for example with [`Replica::with_confirmed`]),
/// never reopening the failed one. Confirmed state and the resume point
/// remain readable on the failed engine for presentation and for seeding
/// that fresh subscription.
pub struct Replica {
    stream: String,
    schema_version: u32,
    registry: Registry,
    state: Option<Node>,
    incarnation: u64,
    watermark: u64,
    phase: Phase,
    channel_open: bool,
    failed: bool,
    resync_attempts: u32,
    out: VecDeque<ReplicaOutput>,
}

impl Replica {
    /// Creates a subscription with no confirmed state: incarnation `0`,
    /// watermark `0`, phase [`Phase::Idle`].
    ///
    /// # Errors
    ///
    /// [`ReplicaError::InvalidStreamName`] when the stream name violates
    /// SP-83, SP-84, or SP-85.
    pub fn new(config: ReplicaConfig) -> Result<Self, ReplicaError> {
        if !validate_stream_name(&config.stream) {
            return Err(ReplicaError::InvalidStreamName);
        }
        Ok(Self::engine(config, None, 0, 0))
    }

    /// Creates a subscription resuming from durable confirmed state: the
    /// first `hello` already echoes `incarnation` and `watermark`, so a
    /// journal-covering owner answers with missing deltas only (SP-13).
    ///
    /// # Errors
    ///
    /// [`ReplicaError::InvalidStreamName`] for an invalid stream name,
    /// [`ReplicaError::ZeroIncarnation`] for incarnation `0` (SP-100), and
    /// [`ReplicaError::InvalidConfirmedState`] when `state` fails validation
    /// against the registry.
    pub fn with_confirmed(
        config: ReplicaConfig,
        state: Node,
        incarnation: u64,
        watermark: u64,
    ) -> Result<Self, ReplicaError> {
        if !validate_stream_name(&config.stream) {
            return Err(ReplicaError::InvalidStreamName);
        }
        if incarnation == 0 {
            return Err(ReplicaError::ZeroIncarnation);
        }
        validate_tree(&state, &config.registry).map_err(ReplicaError::InvalidConfirmedState)?;
        Ok(Self::engine(config, Some(state), incarnation, watermark))
    }

    fn engine(
        config: ReplicaConfig,
        state: Option<Node>,
        incarnation: u64,
        watermark: u64,
    ) -> Self {
        Self {
            stream: config.stream,
            schema_version: config.schema_version,
            registry: config.registry,
            state,
            incarnation,
            watermark,
            phase: Phase::Idle,
            channel_open: false,
            failed: false,
            resync_attempts: 0,
            out: VecDeque::new(),
        }
    }

    /// Handles one input event in transport order.
    ///
    /// Frames arriving while no channel is open are host misuse and are
    /// ignored; the engine never panics on any input sequence.
    /// [`ReplicaInput::ChannelOpened`] is a no-op while a channel is already
    /// open — a fresh channel requires [`ReplicaInput::ChannelClosed`] first —
    /// and after terminal failure (SP-115).
    pub fn handle(&mut self, input: ReplicaInput) {
        match input {
            ReplicaInput::ChannelOpened => self.open_channel(),
            ReplicaInput::ChannelClosed => self.close_channel(),
            ReplicaInput::Frame(bytes) => self.handle_frame(&bytes),
        }
    }

    /// Pulls the next outbound action in emission order.
    pub fn poll_output(&mut self) -> Option<ReplicaOutput> {
        self.out.pop_front()
    }

    /// The current replica phase.
    pub fn phase(&self) -> Phase {
        self.phase
    }

    /// The last confirmed state, retained for presentation through desync,
    /// resync, channel close, and failure (SP-16).
    pub fn state(&self) -> Option<&Node> {
        self.state.as_ref()
    }

    /// Highest contiguous applied seq in the retained incarnation.
    pub fn watermark(&self) -> u64 {
        self.watermark
    }

    /// Retained stream incarnation, `0` when none is confirmed (SP-98).
    pub fn incarnation(&self) -> u64 {
        self.incarnation
    }

    /// The durable resume position a host persists for SP-72 journal resume.
    pub fn resume_point(&self) -> ResumePoint {
        ResumePoint {
            incarnation: self.incarnation,
            watermark: self.watermark,
        }
    }

    /// The stream name this subscription serves.
    pub fn stream(&self) -> &str {
        &self.stream
    }

    /// Whether resync exhaustion has terminally failed this subscription
    /// (SP-115).
    ///
    /// Once `true`, [`ReplicaInput::ChannelOpened`] is ignored and the
    /// subscription never opens a channel again; confirmed state and the
    /// resume point stay readable for presentation and for constructing a
    /// fresh subscription with [`Replica::with_confirmed`]. Recovery is a
    /// fresh subscription, never reopening the failed one.
    pub fn is_failed(&self) -> bool {
        self.failed
    }

    fn open_channel(&mut self) {
        if self.channel_open || self.failed {
            return;
        }
        self.channel_open = true;
        self.resync_attempts = 0;
        self.phase = Phase::AwaitingSnapshot;
        self.out.push_back(ReplicaOutput::Send(SyncMessage::Hello {
            stream: self.stream.clone(),
            incarnation: self.incarnation,
            schema_version: self.schema_version,
            last_seq: self.watermark,
        }));
    }

    fn close_channel(&mut self) {
        self.channel_open = false;
        self.resync_attempts = 0;
        self.phase = Phase::Idle;
        // Sends belong to the dead channel and are dropped. Terminal
        // `Reset`/`Failed` outputs are host instructions, not channel
        // traffic: they stay observable even when the host delivers the
        // close before draining them.
        self.out
            .retain(|output| !matches!(output, ReplicaOutput::Send(_)));
    }

    fn handle_frame(&mut self, bytes: &[u8]) {
        if !self.channel_open {
            return;
        }
        let Ok(message) = decode_message(bytes) else {
            self.reset_channel();
            return;
        };
        match message {
            SyncMessage::Hello { .. } | SyncMessage::Resync => self.reset_channel(),
            SyncMessage::Snapshot {
                seq,
                incarnation,
                payload,
            } => self.handle_snapshot(seq, incarnation, &payload),
            SyncMessage::Delta { seq, ops } => self.handle_delta(seq, &ops),
        }
    }

    /// Applies a valid snapshot in any active phase (SP-35, SP-99),
    /// replacing confirmed state, incarnation, and watermark — including
    /// downward — and resetting the consecutive resync counter (SP-112).
    fn handle_snapshot(&mut self, seq: u64, incarnation: u64, payload: &[u8]) {
        let decoded = if incarnation != 0 && payload.len() <= MAX_SNAPSHOT_BYTES {
            decode_node(payload, &self.registry).ok()
        } else {
            None
        };
        match decoded {
            Some(node) => {
                self.state = Some(node);
                self.incarnation = incarnation;
                self.watermark = seq;
                self.resync_attempts = 0;
                self.phase = Phase::Live;
            }
            None => self.corrupt_snapshot(),
        }
    }

    fn corrupt_snapshot(&mut self) {
        if self.phase == Phase::ResyncPending {
            if self.resync_attempts >= RESYNC_MAX_ATTEMPTS {
                self.fail();
            } else {
                self.resync_attempts += 1;
                self.out.push_back(ReplicaOutput::Send(SyncMessage::Resync));
            }
        } else {
            self.trigger_desync();
        }
    }

    fn handle_delta(&mut self, seq: u64, ops: &[u8]) {
        match self.phase {
            Phase::Idle | Phase::ResyncPending => {}
            Phase::AwaitingSnapshot | Phase::Live => self.handle_active_delta(seq, ops),
        }
    }

    fn handle_active_delta(&mut self, seq: u64, ops: &[u8]) {
        let Some(state) = self.state.as_mut() else {
            self.trigger_desync();
            return;
        };
        if seq <= self.watermark {
            return;
        }
        if Some(seq) != self.watermark.checked_add(1) {
            self.trigger_desync();
            return;
        }
        let applied = decode_batch(ops, &self.registry)
            .map_err(|_| ())
            .and_then(|batch| apply_batch(state, &batch, &self.registry).map_err(|_| ()));
        if applied.is_ok() {
            self.watermark = seq;
            self.phase = Phase::Live;
        } else {
            self.trigger_desync();
        }
    }

    fn trigger_desync(&mut self) {
        if self.resync_attempts >= RESYNC_MAX_ATTEMPTS {
            self.fail();
            return;
        }
        self.resync_attempts += 1;
        self.phase = Phase::ResyncPending;
        self.out.push_back(ReplicaOutput::Send(SyncMessage::Resync));
    }

    fn fail(&mut self) {
        self.channel_open = false;
        self.failed = true;
        self.phase = Phase::Idle;
        self.out.clear();
        self.out.push_back(ReplicaOutput::Failed);
    }

    fn reset_channel(&mut self) {
        self.channel_open = false;
        self.resync_attempts = 0;
        self.phase = Phase::Idle;
        self.out.clear();
        self.out.push_back(ReplicaOutput::Reset);
    }
}
