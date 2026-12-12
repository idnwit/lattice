use std::collections::BTreeMap;

use lattice_sync_state::{
    Batch, Node, Registry, apply_batch, encode_batch, encode_node, validate_tree,
};
use lattice_sync_wire::{SyncMessage, validate_stream_name};

use crate::MAX_SNAPSHOT_BYTES;
use crate::error::OwnerError;
use crate::journal::JournalStore;
use crate::pending::Pending;
use crate::types::{ChannelId, OwnerInput, OwnerOutput, StreamSpec};

struct StreamInner {
    incarnation: u64,
    schema_version: u32,
    state: Node,
    registry: Registry,
    journal: Box<dyn JournalStore>,
    tip: u64,
}

enum ChannelState {
    AwaitingHello,
    Bound { stream: String },
}

/// Frame-safe encoded ops payload bound. The spec names no separate constant;
/// reusing the snapshot bound applies the same conservative 64-byte postcard
/// envelope reserve, so every emitted delta frame fits RPC `MAX_FRAME_LEN`.
const MAX_ENCODED_OPS_BYTES: usize = MAX_SNAPSHOT_BYTES;

enum CatchupPlan {
    Snapshot(SyncMessage),
    Deltas(Vec<SyncMessage>),
    None,
}

/// Sans-IO deterministic owner engine.
///
/// The engine owns stream state, tips, journals, channel bindings, and bounded
/// outbound queues. It performs no I/O and uses no clock or randomness; all
/// ordering derives from input order and `BTreeMap` keys.
pub struct Owner {
    streams: BTreeMap<String, StreamInner>,
    retired: BTreeMap<String, Vec<u64>>,
    channels: BTreeMap<ChannelId, ChannelState>,
    pending: BTreeMap<ChannelId, Pending>,
}

impl Owner {
    /// Creates an owner with no streams or channels.
    pub fn new() -> Self {
        Self {
            streams: BTreeMap::new(),
            retired: BTreeMap::new(),
            channels: BTreeMap::new(),
            pending: BTreeMap::new(),
        }
    }

    /// Registers a stream at tip 0.
    ///
    /// # Errors
    ///
    /// Returns registration errors for an invalid name, zero incarnation,
    /// duplicate live name, reused retired incarnation, or invalid initial state.
    pub fn register_stream(&mut self, spec: StreamSpec) -> Result<(), OwnerError> {
        if !validate_stream_name(&spec.name) {
            return Err(OwnerError::InvalidStreamName);
        }
        if spec.incarnation == 0 {
            return Err(OwnerError::ZeroIncarnation);
        }
        if self.streams.contains_key(&spec.name) {
            return Err(OwnerError::DuplicateStream);
        }
        if self
            .retired
            .get(&spec.name)
            .is_some_and(|used| used.contains(&spec.incarnation))
        {
            return Err(OwnerError::IncarnationReuse);
        }
        validate_tree(&spec.initial, &spec.registry).map_err(OwnerError::InvalidInitialState)?;
        self.streams.insert(
            spec.name.clone(),
            StreamInner {
                incarnation: spec.incarnation,
                schema_version: spec.schema_version,
                state: spec.initial,
                registry: spec.registry,
                journal: spec.journal,
                tip: 0,
            },
        );
        Ok(())
    }

    /// Removes a stream and resets every channel bound to it.
    ///
    /// Returns `true` when a live stream was removed.
    pub fn remove_stream(&mut self, name: &str) -> bool {
        let Some(stream) = self.streams.remove(name) else {
            return false;
        };
        self.retired
            .entry(name.to_owned())
            .or_default()
            .push(stream.incarnation);
        let bound = self.bound_channels(name);
        for channel in bound {
            self.reset_channel(channel);
        }
        true
    }

    /// Opens an unattributed channel awaiting exactly one `hello`.
    ///
    /// Reopening a reused channel id replaces any stale pending state with a
    /// fresh queue, so remnants of a previous binding can never leak into the
    /// new binding.
    pub fn open_channel(&mut self, channel: ChannelId) {
        self.channels.insert(channel, ChannelState::AwaitingHello);
        self.pending.insert(channel, Pending::default());
    }

    /// Handles one input event in transport order.
    ///
    /// # Errors
    ///
    /// Returns owner bugs that prevent emission, currently an oversized snapshot.
    /// Peer protocol violations reset the channel and return `Ok(())`.
    pub fn handle(&mut self, channel: ChannelId, input: OwnerInput) -> Result<(), OwnerError> {
        match input {
            OwnerInput::Closed => {
                self.channels.remove(&channel);
                self.pending.remove(&channel);
                Ok(())
            }
            OwnerInput::Message(message) => self.handle_message(channel, message),
        }
    }

    /// Pulls the next outbound action, reset first, then catchup, then live.
    pub fn poll_outbound(&mut self) -> Option<(ChannelId, OwnerOutput)> {
        let ids = self.pending.keys().copied().collect::<Vec<_>>();
        for id in ids.iter().copied() {
            if self.pending.get(&id).is_some_and(|pending| pending.reset) {
                self.pending.remove(&id);
                return Some((id, OwnerOutput::Reset));
            }
        }
        for id in ids.iter().copied() {
            if let Some(pending) = self.pending.get_mut(&id)
                && let Some(message) = pending.catchup.pop_front()
            {
                return Some((id, OwnerOutput::Message(message)));
            }
        }
        for id in ids {
            if let Some(pending) = self.pending.get_mut(&id)
                && let Some(message) = pending.pop_live()
            {
                return Some((id, OwnerOutput::Message(message)));
            }
        }
        None
    }

    /// Validates and atomically applies one batch, journals it, and fans it out.
    ///
    /// # Errors
    ///
    /// Returns an error without journaling, fanout, or advancing the tip for an
    /// unknown stream, invalid batch, frame-oversized canonical encoded ops, or journal append failure.
    pub fn apply(&mut self, stream_name: &str, batch: &Batch) -> Result<(), OwnerError> {
        let encoded = encode_batch(batch);
        if encoded.len() > MAX_ENCODED_OPS_BYTES {
            return Err(OwnerError::OpsTooLarge { len: encoded.len() });
        }
        let Some(stream) = self.streams.get_mut(stream_name) else {
            return Err(OwnerError::UnknownStream);
        };
        let seq = stream
            .tip
            .checked_add(1)
            .ok_or(OwnerError::SequenceExhausted)?;
        let mut next_state = stream.state.clone();
        apply_batch(&mut next_state, batch, &stream.registry).map_err(OwnerError::InvalidBatch)?;
        stream.journal.append(seq, &encoded)?;
        stream.state = next_state;
        stream.tip = seq;
        self.fanout(stream_name, seq, encoded);
        Ok(())
    }

    /// Current authoritative state of a stream, when registered.
    pub fn state(&self, stream: &str) -> Option<&Node> {
        self.streams.get(stream).map(|inner| &inner.state)
    }

    /// Current tip of a stream, when registered.
    pub fn tip(&self, stream: &str) -> Option<u64> {
        self.streams.get(stream).map(|inner| inner.tip)
    }

    fn handle_message(
        &mut self,
        channel: ChannelId,
        message: SyncMessage,
    ) -> Result<(), OwnerError> {
        if !self.channels.contains_key(&channel) {
            return Ok(());
        }
        match message {
            SyncMessage::Hello {
                stream,
                incarnation,
                schema_version,
                last_seq,
            } => self.handle_hello(channel, stream, incarnation, schema_version, last_seq),
            SyncMessage::Resync => self.handle_resync(channel),
            SyncMessage::Snapshot { .. } | SyncMessage::Delta { .. } => {
                self.reset_channel(channel);
                Ok(())
            }
        }
    }

    fn handle_hello(
        &mut self,
        channel: ChannelId,
        stream: String,
        incarnation: u64,
        schema_version: u32,
        last_seq: u64,
    ) -> Result<(), OwnerError> {
        if matches!(
            self.channels.get(&channel),
            Some(ChannelState::Bound { .. })
        ) || !validate_stream_name(&stream)
        {
            self.reset_channel(channel);
            return Ok(());
        }
        let Some(inner) = self.streams.get(&stream) else {
            self.reset_channel(channel);
            return Ok(());
        };
        if schema_version != inner.schema_version {
            self.reset_channel(channel);
            return Ok(());
        }
        let plan = plan_catchup(inner, incarnation, last_seq)?;
        self.channels
            .insert(channel, ChannelState::Bound { stream });
        let pending = self.pending.entry(channel).or_default();
        enqueue_plan(pending, plan);
        Ok(())
    }

    fn handle_resync(&mut self, channel: ChannelId) -> Result<(), OwnerError> {
        let Some(ChannelState::Bound { stream }) = self.channels.get(&channel) else {
            self.reset_channel(channel);
            return Ok(());
        };
        let Some(inner) = self.streams.get(stream) else {
            self.reset_channel(channel);
            return Ok(());
        };
        let snapshot = snapshot_message(inner)?;
        let pending = self.pending.entry(channel).or_default();
        pending.clear_queues();
        pending.catchup.push_back(snapshot);
        Ok(())
    }

    fn fanout(&mut self, stream_name: &str, seq: u64, ops: Vec<u8>) {
        let ops_len = ops.len();
        let targets = self.bound_channels(stream_name);
        let mut resets = Vec::new();
        for channel in targets {
            let accepted = self.pending.get_mut(&channel).is_some_and(|pending| {
                pending.push_live(
                    SyncMessage::Delta {
                        seq,
                        ops: ops.clone(),
                    },
                    ops_len,
                )
            });
            if !accepted {
                resets.push(channel);
            }
        }
        for channel in resets {
            self.reset_channel(channel);
        }
    }

    fn bound_channels(&self, stream_name: &str) -> Vec<ChannelId> {
        self.channels
            .iter()
            .filter_map(|(id, state)| match state {
                ChannelState::Bound { stream } if stream == stream_name => Some(*id),
                _ => None,
            })
            .collect()
    }

    fn reset_channel(&mut self, channel: ChannelId) {
        self.channels.remove(&channel);
        let pending = self.pending.entry(channel).or_default();
        pending.clear_queues();
        pending.reset = true;
    }
}

impl Default for Owner {
    fn default() -> Self {
        Self::new()
    }
}

fn enqueue_plan(pending: &mut Pending, plan: CatchupPlan) {
    match plan {
        CatchupPlan::Snapshot(snapshot) => pending.catchup.push_back(snapshot),
        CatchupPlan::Deltas(deltas) => pending.catchup.extend(deltas),
        CatchupPlan::None => {}
    }
}

fn plan_catchup(
    stream: &StreamInner,
    incarnation: u64,
    last_seq: u64,
) -> Result<CatchupPlan, OwnerError> {
    if last_seq == 0 || incarnation != stream.incarnation || last_seq > stream.tip {
        return snapshot_message(stream).map(CatchupPlan::Snapshot);
    }
    if last_seq == stream.tip {
        return Ok(CatchupPlan::None);
    }
    let Some(first) = last_seq.checked_add(1) else {
        return snapshot_message(stream).map(CatchupPlan::Snapshot);
    };
    let mut deltas = Vec::new();
    let mut seq = first;
    while seq <= stream.tip {
        let Some(ops) = stream.journal.get(seq) else {
            return snapshot_message(stream).map(CatchupPlan::Snapshot);
        };
        deltas.push(SyncMessage::Delta {
            seq,
            ops: ops.to_vec(),
        });
        seq = seq.saturating_add(1);
    }
    Ok(CatchupPlan::Deltas(deltas))
}

fn snapshot_message(stream: &StreamInner) -> Result<SyncMessage, OwnerError> {
    let payload = encode_node(&stream.state);
    if payload.len() > MAX_SNAPSHOT_BYTES {
        return Err(OwnerError::SnapshotTooLarge { len: payload.len() });
    }
    Ok(SyncMessage::Snapshot {
        seq: stream.tip,
        incarnation: stream.incarnation,
        payload,
    })
}
