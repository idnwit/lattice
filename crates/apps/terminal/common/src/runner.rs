use std::time::Duration;

use lattice_sync_state::Node;
use lattice_terminal_emulator::{
    Emulator, KeyAction as EmuKeyAction, KeyRequest, Modifiers, MouseRequest, Publication,
};

use crate::delta::encode_state_delta;
use crate::error::TermError;
use crate::published::Published;
use crate::query_wire::{
    ClipboardTextRequest, ClipboardTextResult, ScrollbackBeforeRequest, encode_scrollback_error,
    encode_scrollback_ok,
};
use crate::rpc::{
    KeyAction, TermKeyRequest, TermMouseRequest, TermPasteRequest, TermResizeRequest,
};
use crate::state::{TerminalState, decode_terminal_state, encode_terminal_state};

/// Template name declared by the terminal app manifest.
pub const SHELL_TEMPLATE: &str = "shell";
/// Default terminal columns.
pub const DEFAULT_COLS: u32 = 80;
/// Default terminal rows.
pub const DEFAULT_ROWS: u32 = 24;
/// Synthetic clock step used to bound synchronized-update holds without a clock.
const CLOCK_STEP: Duration = Duration::from_millis(100);

/// One process-host effect requested by runner logic.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RunnerEffect {
    /// Spawn the declared `shell` template at the given size.
    Spawn {
        /// Column count.
        cols: u16,
        /// Row count.
        rows: u16,
    },
    /// Write bytes to the child PTY.
    Write(Vec<u8>),
    /// Write terminal query replies, dropped when the input queue is full
    /// (TE-28).
    Reply(Vec<u8>),
    /// Resize the child PTY.
    Resize {
        /// Column count.
        cols: u16,
        /// Row count.
        rows: u16,
    },
    /// Finish the instance through the platform finish path.
    Finish,
}

/// Pure runner-side terminal logic over the emulator.
pub struct RunnerLogic {
    emulator: Emulator,
    published: Published,
    shell: Option<(u64, u64)>,
    clock: Duration,
    loaded: Option<TerminalState>,
    committed: TerminalState,
    prev_committed: Option<TerminalState>,
    pending_patch: Option<lattice_terminal_grid::GridPatch>,
}

impl RunnerLogic {
    /// Creates logic at the default 80 by 24 blank screen with no shell.
    pub fn new() -> Result<Self, TermError> {
        let emulator = Emulator::new(DEFAULT_COLS, DEFAULT_ROWS).map_err(|_| TermError::BadSize)?;
        let snapshot = emulator.snapshot().map_err(|_| TermError::BadRequest)?;
        let published = Published::of(&emulator, snapshot);
        let committed = published.state(&emulator).ok_or(TermError::BadRequest)?;
        Ok(Self {
            emulator,
            published,
            shell: None,
            clock: Duration::ZERO,
            loaded: None,
            committed,
            prev_committed: None,
            pending_patch: None,
        })
    }

    /// Handles empty v1 initialization and returns the shell spawn effect.
    ///
    /// # Errors
    ///
    /// [`TermError::BadRequest`] for nonempty init params.
    pub fn init(&mut self, params: &[u8]) -> Result<Vec<RunnerEffect>, TermError> {
        if !params.is_empty() {
            return Err(TermError::BadRequest);
        }
        *self = Self::new()?;
        Ok(vec![RunnerEffect::Spawn {
            cols: u16::try_from(DEFAULT_COLS).unwrap_or(80),
            rows: u16::try_from(DEFAULT_ROWS).unwrap_or(24),
        }])
    }

    /// Records the spawned shell reference returned by the process host.
    pub fn set_shell(&mut self, proc: u64, epoch: u64) {
        self.shell = Some((proc, epoch));
    }

    /// Validates and restores committed state bytes.
    ///
    /// # Errors
    ///
    /// [`TermError::InvalidState`] for malformed or invalid state bytes.
    pub fn load(&mut self, bytes: &[u8]) -> Result<(), TermError> {
        let state = decode_terminal_state(bytes)?;
        let cols = state.snapshot().size().cols();
        let rows = state.snapshot().size().rows();
        let emulator = Emulator::new(cols, rows).map_err(|_| TermError::InvalidState)?;
        self.emulator = emulator;
        self.published = Published::restored(&state);
        self.shell = None;
        self.clock = Duration::ZERO;
        self.committed = state.clone();
        self.prev_committed = None;
        self.pending_patch = None;
        self.loaded = Some(state);
        Ok(())
    }

    /// Current committed state node.
    pub fn state(&self) -> Node {
        if let Some(state) = &self.loaded {
            return state.to_node();
        }
        self.live_state()
            .map_or(Node::Null, |state| state.to_node())
    }

    /// Canonical committed state bytes.
    pub fn state_bytes(&self) -> Vec<u8> {
        if let Some(state) = &self.loaded {
            return encode_terminal_state(state);
        }
        self.live_state()
            .map(|state| encode_terminal_state(&state))
            .unwrap_or_default()
    }

    /// Canonical delta batch bytes for the most recent state transition.
    pub fn state_delta(&self) -> Vec<u8> {
        let Some(prev) = &self.prev_committed else {
            return Vec::new();
        };
        encode_state_delta(prev, &self.committed, self.pending_patch.as_ref())
    }

    fn live_state(&self) -> Option<TerminalState> {
        self.published.state(&self.emulator)
    }

    fn record_transition(
        &mut self,
        prev: TerminalState,
        patch: Option<lattice_terminal_grid::GridPatch>,
    ) {
        if let Some(next) = self.live_state()
            && next != prev
        {
            self.prev_committed = Some(prev);
            self.committed = next;
            self.pending_patch = patch;
        } else {
            self.prev_committed = None;
            self.pending_patch = None;
        }
    }

    /// Handles a PTY output event from the shell, returning reply writes.
    ///
    /// # Errors
    ///
    /// [`TermError::BadRequest`] when emulator feed or publication fails.
    pub fn output(
        &mut self,
        proc: u64,
        epoch: u64,
        bytes: &[u8],
    ) -> Result<Vec<RunnerEffect>, TermError> {
        if self.shell != Some((proc, epoch)) {
            return Ok(Vec::new());
        }
        let prev = self.committed.clone();
        self.loaded = None;
        self.clock = self.clock.saturating_add(CLOCK_STEP);
        self.emulator
            .feed(bytes, self.clock)
            .map_err(|_| TermError::BadRequest)?;
        let patch = self.refresh_publication()?;
        self.record_transition(prev, patch);
        let replies = self.emulator.take_replies();
        if replies.is_empty() {
            Ok(Vec::new())
        } else {
            Ok(vec![RunnerEffect::Reply(replies)])
        }
    }

    /// Handles a shell exit event, returning the finish effect.
    pub fn exit(&mut self, proc: u64, epoch: u64) -> Vec<RunnerEffect> {
        if self.shell == Some((proc, epoch)) {
            self.shell = None;
            vec![RunnerEffect::Finish]
        } else {
            Vec::new()
        }
    }

    /// Handles one terminal intent and returns process effects.
    ///
    /// # Errors
    ///
    /// [`TermError`] exact wire code for the action.
    pub fn intent(&mut self, method: &str, payload: &[u8]) -> Result<Vec<RunnerEffect>, TermError> {
        if self.shell.is_none() {
            return Err(TermError::NoShell);
        }
        match method {
            "key" => self.key(TermKeyRequest::decode(payload)?),
            "paste" => self.paste(TermPasteRequest::decode(payload)?),
            "mouse" => self.mouse(TermMouseRequest::decode(payload)?),
            "resize" => self.resize(TermResizeRequest::decode(payload)?),
            _ => Err(TermError::BadRequest),
        }
    }

    fn key(&mut self, request: TermKeyRequest) -> Result<Vec<RunnerEffect>, TermError> {
        let (shift, ctrl, alt, meta) = request.modifiers();
        let action = match request.action() {
            KeyAction::Press => EmuKeyAction::Press,
            KeyAction::Repeat => EmuKeyAction::Repeat,
            KeyAction::Release => EmuKeyAction::Release,
        };
        let encoded = self
            .emulator
            .encode_key(&KeyRequest::new(
                request.name().clone(),
                action,
                Modifiers::new(shift, ctrl, alt, meta),
            ))
            .map_err(map_emulator);
        Ok(write_effect(encoded?))
    }

    fn paste(&mut self, request: TermPasteRequest) -> Result<Vec<RunnerEffect>, TermError> {
        let encoded = self
            .emulator
            .encode_paste(request.text())
            .map_err(map_emulator)?;
        Ok(write_effect(encoded))
    }

    fn mouse(&mut self, request: TermMouseRequest) -> Result<Vec<RunnerEffect>, TermError> {
        let (shift, ctrl, alt, meta) = request.modifiers();
        let encoded = self
            .emulator
            .encode_mouse(&MouseRequest::new(
                request.action(),
                request.button(),
                request.col(),
                request.row(),
                Modifiers::new(shift, ctrl, alt, meta),
            ))
            .map_err(map_emulator)?;
        Ok(write_effect(encoded))
    }

    fn resize(&mut self, request: TermResizeRequest) -> Result<Vec<RunnerEffect>, TermError> {
        let cols = request.cols();
        let rows = request.rows();
        if cols == 0 || rows == 0 {
            return Err(TermError::BadSize);
        }
        let current = self.published.snapshot.size();
        if current.cols() == cols && current.rows() == rows {
            return Ok(Vec::new());
        }
        let prev = self.committed.clone();
        self.loaded = None;
        self.emulator.resize(cols, rows).map_err(map_emulator)?;
        let patch = self.refresh_publication()?;
        self.record_transition(prev, patch);
        Ok(vec![RunnerEffect::Resize {
            cols: u16::try_from(cols).map_err(|_| TermError::BadSize)?,
            rows: u16::try_from(rows).map_err(|_| TermError::BadSize)?,
        }])
    }

    fn refresh_publication(
        &mut self,
    ) -> Result<Option<lattice_terminal_grid::GridPatch>, TermError> {
        match self.emulator.publication(self.clock) {
            Ok(Publication::Patch(patch)) => {
                let snapshot = self
                    .emulator
                    .snapshot()
                    .map_err(|_| TermError::BadRequest)?;
                self.published = Published::of(&self.emulator, snapshot);
                Ok(Some(patch))
            }
            // The same cells may have new row facts, such as a wrapped flag.
            Ok(Publication::Unchanged) => {
                let snapshot = self.published.snapshot.clone();
                self.published = Published::of(&self.emulator, snapshot);
                Ok(None)
            }
            Ok(Publication::Held { .. }) => Ok(None),
            Err(error) => Err(map_emulator(error)),
        }
    }

    /// Serves the read-only `scrollback_before` and `clipboard_text` queries.
    ///
    /// # Errors
    ///
    /// [`TermError::BadRequest`] for an unknown method. A malformed request is
    /// an `error(bad_request)` result.
    pub fn query(&mut self, method: &str, payload: &[u8]) -> Result<Vec<u8>, TermError> {
        match method {
            "scrollback_before" => Ok(self.scrollback_before(payload)),
            "clipboard_text" => Ok(self.clipboard_text(payload).encode()),
            _ => Err(TermError::BadRequest),
        }
    }

    /// TR-19 and TR-20: only the latest accepted write is answered.
    fn clipboard_text(&self, payload: &[u8]) -> ClipboardTextResult {
        let text = ClipboardTextRequest::decode(payload)
            .ok()
            .and_then(|request| self.emulator.clipboard_text(request.seq));
        match text {
            Some(text) => ClipboardTextResult::Ok(text.to_owned()),
            None => ClipboardTextResult::Error(TermError::BadRequest.into()),
        }
    }

    fn scrollback_before(&mut self, payload: &[u8]) -> Vec<u8> {
        let request = match ScrollbackBeforeRequest::decode(payload) {
            Ok(request) => request,
            Err(_) => return encode_scrollback_error(TermError::BadRequest),
        };
        match self.emulator.scrollback_before(
            request.epoch(),
            request.before_seq(),
            request.limit(),
        ) {
            Ok(page) => encode_scrollback_ok(page.rows(), page.has_more()),
            Err(error) => encode_scrollback_error(map_emulator(error)),
        }
    }
}

impl Default for RunnerLogic {
    #[expect(
        clippy::expect_used,
        reason = "80x24 default emulator construction is valid; failure would be an invariant bug"
    )]
    fn default() -> Self {
        Self::new().expect("default terminal emulator size is valid")
    }
}

fn write_effect(bytes: Vec<u8>) -> Vec<RunnerEffect> {
    if bytes.is_empty() {
        Vec::new()
    } else {
        vec![RunnerEffect::Write(bytes)]
    }
}

fn map_emulator(error: lattice_terminal_emulator::EmulatorError) -> TermError {
    match error.code() {
        "bad_size" => TermError::BadSize,
        "bad_epoch" => TermError::BadEpoch,
        "bad_request" => TermError::BadRequest,
        _ => TermError::BadRequest,
    }
}
