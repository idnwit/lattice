use crate::error::WasmRuntimeError;

/// One export of the runner world relevant to invocation ordering.
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, PartialOrd, Ord)]
pub enum RunnerExport {
    /// New-instance initialization.
    Init,
    /// Recovery load.
    Load,
    /// App intent dispatch.
    Intent,
    /// Complete-state read.
    State,
    /// 1.1.0 optional exact delta batch read.
    StateDelta,
    /// 1.1.0 process event delivery.
    ProcessEvent,
    /// 1.1.0 read-only app query dispatch.
    Query,
}

/// Completion outcome of one runner export invocation.
///
/// `AppError` is the declared error string of a WIT `result`. It exists only
/// for `init`, `load`, `intent`, `process-event`, and `query`; `state` returns
/// bytes and has no app-error outcome. `Trap` also represents exhaustion of
/// memory, fuel, or time and always closes this component-instance order
/// guard.
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, PartialOrd, Ord)]
pub enum RunnerCompletion {
    /// The export returned its success value.
    Success,
    /// The export returned its declared app-error value.
    AppError,
    /// The export trapped or exhausted a resource limit.
    Trap,
}

/// Lifecycle stage tracked by [`RunnerInvocationOrder`].
#[derive(Clone, Copy, Debug, Default, Hash, PartialEq, Eq, PartialOrd, Ord)]
pub enum RunnerStage {
    /// No start export has successfully completed.
    #[default]
    Created,
    /// The single start export succeeded; its transaction's `state` read is
    /// the only export allowed next, or a replay `process-event` (WH-58).
    StartExportSucceeded,
    /// The start transaction's `state` read completed; the host must now
    /// decide the transaction outcome before any further export.
    StartStateRead,
    /// The initialization or recovery transaction succeeded; transaction
    /// exports and non-transactional `state` may run.
    Ready,
    /// One transaction export (`intent`, `process-event`, or `query`)
    /// completed; exactly one post-transaction `state` export must run next.
    IntentCompleted,
    /// The post-transaction `state` read completed; the host may optionally
    /// invoke one `state-delta` for an intent or process-event transaction,
    /// then must explicitly close the transaction boundary.
    IntentStateRead,
    /// The optional post-transaction `state-delta` completed; the host must
    /// explicitly close the transaction boundary before another export.
    IntentDeltaRead,
    /// This component-instance order guard is closed and permits no calls.
    Closed,
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
enum TransactionKind {
    Intent,
    ProcessEvent,
    Query,
}

impl TransactionKind {
    const fn from_export(export: RunnerExport) -> Option<Self> {
        match export {
            RunnerExport::Intent => Some(Self::Intent),
            RunnerExport::ProcessEvent => Some(Self::ProcessEvent),
            RunnerExport::Query => Some(Self::Query),
            _ => None,
        }
    }

    const fn allows_delta(self) -> bool {
        matches!(self, Self::Intent | Self::ProcessEvent)
    }
}

/// Sans-IO invocation order guard of one runner component instance.
///
/// The guard enforces strict serialization (WR-33), exactly one first
/// `init` or `load` (WR-41), no transaction export before the host marks the
/// initialization or recovery transaction successful (WR-43), exactly one
/// post-transaction `state` read (WH-9), at most one `state-delta` only for
/// intent and process-event transactions (WH-51, WH-64, WH-65), and an
/// explicit host-closed ordering boundary before the next transaction.
/// Validation, canonical state comparison, commit or no-commit decisions,
/// failure counts, re-instantiation, and RPC responses remain host behavior.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RunnerInvocationOrder {
    active: Option<RunnerExport>,
    stage: RunnerStage,
    replay: bool,
    transaction: Option<TransactionKind>,
}

impl RunnerInvocationOrder {
    /// Creates a guard before the first runner invocation.
    pub fn new() -> Self {
        Self::default()
    }

    /// The export currently in flight, when one exists.
    pub const fn active(&self) -> Option<RunnerExport> {
        self.active
    }

    /// The current host-independent lifecycle stage.
    pub const fn stage(&self) -> RunnerStage {
        self.stage
    }

    /// Begins one serialized runner export invocation.
    ///
    /// # Errors
    ///
    /// [`WasmRuntimeError::InvocationBusy`] when another export is active,
    /// or a lifecycle variant when the export is not legal in this stage.
    pub fn begin(&mut self, export: RunnerExport) -> Result<(), WasmRuntimeError> {
        if self.active.is_some() {
            return Err(WasmRuntimeError::InvocationBusy);
        }
        self.check_begin(export)?;
        self.active = Some(export);
        Ok(())
    }

    /// Marks the active invocation finished with an explicit completion
    /// outcome.
    ///
    /// A guest app-error in `init` or `load` fails before `state` and closes
    /// the guard (WH-34). A guest app-error in a transaction export still
    /// requires the post-transaction `state` read. A trap closes the guard in
    /// every stage.
    ///
    /// # Errors
    ///
    /// [`WasmRuntimeError::NoActiveInvocation`],
    /// [`WasmRuntimeError::InvocationMismatch`], or
    /// [`WasmRuntimeError::InvalidRunnerCompletion`] when the outcome cannot
    /// occur for the active export shape and stage.
    pub fn finish(
        &mut self,
        export: RunnerExport,
        completion: RunnerCompletion,
    ) -> Result<(), WasmRuntimeError> {
        self.check_finished(export)?;
        let previous = self.stage;
        let next = self.next_stage(completion, export)?;
        self.active = None;
        self.stage = next;
        if matches!(completion, RunnerCompletion::Trap) {
            self.transaction = None;
        } else if previous == RunnerStage::Ready
            && next == RunnerStage::IntentCompleted
            && let Some(kind) = TransactionKind::from_export(export)
        {
            self.transaction = Some(kind);
        }
        Ok(())
    }

    fn next_stage(
        &self,
        completion: RunnerCompletion,
        export: RunnerExport,
    ) -> Result<RunnerStage, WasmRuntimeError> {
        match (completion, export, self.stage) {
            (RunnerCompletion::Trap, _, _) => Ok(RunnerStage::Closed),
            (
                RunnerCompletion::Success,
                RunnerExport::Init | RunnerExport::Load,
                RunnerStage::Created,
            ) => Ok(RunnerStage::StartExportSucceeded),
            (RunnerCompletion::Success, RunnerExport::State, RunnerStage::StartExportSucceeded) => {
                Ok(RunnerStage::StartStateRead)
            }
            (
                RunnerCompletion::Success,
                RunnerExport::Intent | RunnerExport::ProcessEvent | RunnerExport::Query,
                RunnerStage::Ready,
            ) => Ok(RunnerStage::IntentCompleted),
            (
                RunnerCompletion::Success,
                RunnerExport::ProcessEvent,
                RunnerStage::StartExportSucceeded,
            ) if self.replay => Ok(RunnerStage::StartExportSucceeded),
            (RunnerCompletion::Success, RunnerExport::StateDelta, RunnerStage::IntentStateRead) => {
                Ok(RunnerStage::IntentDeltaRead)
            }
            (RunnerCompletion::Success, RunnerExport::State, RunnerStage::IntentCompleted) => {
                Ok(RunnerStage::IntentStateRead)
            }
            (RunnerCompletion::Success, RunnerExport::State, RunnerStage::Ready) => {
                Ok(RunnerStage::Ready)
            }
            (
                RunnerCompletion::AppError,
                RunnerExport::Init | RunnerExport::Load,
                RunnerStage::Created,
            ) => Ok(RunnerStage::Closed),
            (
                RunnerCompletion::AppError,
                RunnerExport::Intent | RunnerExport::ProcessEvent | RunnerExport::Query,
                RunnerStage::Ready,
            ) => Ok(RunnerStage::IntentCompleted),
            (
                RunnerCompletion::AppError,
                RunnerExport::ProcessEvent,
                RunnerStage::StartExportSucceeded,
            ) if self.replay => Ok(RunnerStage::Closed),
            _ => Err(WasmRuntimeError::InvalidRunnerCompletion),
        }
    }

    /// Marks the component instance dead outside a normal export completion.
    ///
    /// This is the host-observed `dead` failure class: the active invocation,
    /// if any, is abandoned and this component-instance guard closes. A host
    /// re-instantiation uses a fresh guard.
    pub fn mark_dead(&mut self) {
        self.active = None;
        self.stage = RunnerStage::Closed;
        self.transaction = None;
    }

    /// Marks the initialization or recovery transaction successful after
    /// its `state` read and all host validation and commit conditions.
    ///
    /// # Errors
    ///
    /// [`WasmRuntimeError::RunnerStartTransactionIncomplete`] unless the
    /// guard is exactly in [`RunnerStage::StartStateRead`] with no active
    /// invocation.
    pub fn start_transaction_succeeded(&mut self) -> Result<(), WasmRuntimeError> {
        if self.active.is_some() || self.stage != RunnerStage::StartStateRead {
            return Err(WasmRuntimeError::RunnerStartTransactionIncomplete);
        }
        self.stage = RunnerStage::Ready;
        self.transaction = None;
        Ok(())
    }

    /// Marks the initialization or recovery transaction failed after its
    /// `state` read, closing this component-instance order guard.
    ///
    /// # Errors
    ///
    /// [`WasmRuntimeError::RunnerStartTransactionIncomplete`] unless the
    /// guard is exactly in [`RunnerStage::StartStateRead`] with no active
    /// invocation.
    pub fn start_transaction_failed(&mut self) -> Result<(), WasmRuntimeError> {
        if self.active.is_some() || self.stage != RunnerStage::StartStateRead {
            return Err(WasmRuntimeError::RunnerStartTransactionIncomplete);
        }
        self.stage = RunnerStage::Closed;
        self.transaction = None;
        Ok(())
    }

    /// Enables 1.1.0 journal replay mode: after a successful `init`, the host
    /// delivers retained journal events through `process-event` before the one
    /// post-replay `state` read (WH-58).
    ///
    /// # Errors
    ///
    /// [`WasmRuntimeError::RunnerStartRequired`] unless this guard is still
    /// in its initial created stage.
    pub fn enable_replay(&mut self) -> Result<(), WasmRuntimeError> {
        if self.active.is_some() || self.stage != RunnerStage::Created {
            return Err(WasmRuntimeError::RunnerStartRequired);
        }
        self.replay = true;
        Ok(())
    }

    /// Whether journal replay mode is enabled.
    pub const fn replay_enabled(&self) -> bool {
        self.replay
    }

    /// Closes one intent transaction boundary after its mandatory `state`
    /// read and optional `state-delta`.
    ///
    /// # Errors
    ///
    /// [`WasmRuntimeError::RunnerIntentTransactionIncomplete`] unless the
    /// guard is in a post-intent state stage with no active invocation.
    pub fn finish_intent_transaction(&mut self) -> Result<(), WasmRuntimeError> {
        self.finish_transaction(TransactionKind::Intent)
    }

    /// Closes one `process-event` transaction boundary.
    ///
    /// # Errors
    ///
    /// [`WasmRuntimeError::RunnerIntentTransactionIncomplete`] unless the
    /// guard is in a post-process-event state stage with no active invocation.
    pub fn finish_process_event_transaction(&mut self) -> Result<(), WasmRuntimeError> {
        self.finish_transaction(TransactionKind::ProcessEvent)
    }

    /// Closes one read-only query transaction boundary.
    ///
    /// # Errors
    ///
    /// [`WasmRuntimeError::RunnerIntentTransactionIncomplete`] unless the
    /// guard is in a post-query state stage with no active invocation.
    pub fn finish_query_transaction(&mut self) -> Result<(), WasmRuntimeError> {
        self.finish_transaction(TransactionKind::Query)
    }

    fn finish_transaction(&mut self, kind: TransactionKind) -> Result<(), WasmRuntimeError> {
        let valid_stage = matches!(
            self.stage,
            RunnerStage::IntentStateRead | RunnerStage::IntentDeltaRead
        );
        if self.active.is_some() || !valid_stage || self.transaction != Some(kind) {
            return Err(WasmRuntimeError::RunnerIntentTransactionIncomplete);
        }
        self.stage = RunnerStage::Ready;
        self.transaction = None;
        Ok(())
    }

    fn check_begin(&self, export: RunnerExport) -> Result<(), WasmRuntimeError> {
        match (self.stage, export) {
            (RunnerStage::Closed, _) => Err(WasmRuntimeError::RunnerInstanceClosed),
            (RunnerStage::Created, RunnerExport::Init | RunnerExport::Load) => Ok(()),
            (RunnerStage::Created, _) => Err(WasmRuntimeError::RunnerStartRequired),
            (_, RunnerExport::Init | RunnerExport::Load) => {
                Err(WasmRuntimeError::RunnerStartAlreadyUsed)
            }
            (RunnerStage::StartExportSucceeded, RunnerExport::State) => Ok(()),
            (RunnerStage::StartExportSucceeded, RunnerExport::ProcessEvent) if self.replay => {
                Ok(())
            }
            (
                RunnerStage::Ready,
                RunnerExport::Intent
                | RunnerExport::ProcessEvent
                | RunnerExport::Query
                | RunnerExport::State,
            ) => Ok(()),
            (RunnerStage::IntentCompleted, RunnerExport::State) => Ok(()),
            (
                RunnerStage::IntentCompleted,
                RunnerExport::Intent | RunnerExport::ProcessEvent | RunnerExport::Query,
            ) => Err(WasmRuntimeError::RunnerIntentStateRequired),
            (RunnerStage::Ready | RunnerStage::IntentCompleted, RunnerExport::StateDelta) => {
                Err(WasmRuntimeError::RunnerIntentStateRequired)
            }
            (RunnerStage::IntentStateRead, RunnerExport::StateDelta) => {
                if self.transaction.is_some_and(TransactionKind::allows_delta) {
                    Ok(())
                } else {
                    Err(WasmRuntimeError::RunnerIntentTransactionIncomplete)
                }
            }
            (RunnerStage::IntentStateRead | RunnerStage::IntentDeltaRead, _) => {
                Err(WasmRuntimeError::RunnerIntentTransactionIncomplete)
            }
            (RunnerStage::StartExportSucceeded | RunnerStage::StartStateRead, _) => {
                Err(WasmRuntimeError::RunnerStartTransactionIncomplete)
            }
        }
    }

    fn check_finished(&self, export: RunnerExport) -> Result<(), WasmRuntimeError> {
        let Some(active) = self.active else {
            return Err(WasmRuntimeError::NoActiveInvocation);
        };
        if active != export {
            return Err(WasmRuntimeError::InvocationMismatch);
        }
        Ok(())
    }
}
