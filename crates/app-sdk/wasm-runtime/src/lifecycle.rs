use crate::error::WasmRuntimeError;

/// One export of the viewer world relevant to invocation ordering.
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, PartialOrd, Ord)]
pub enum ViewerExport {
    /// Full-state load.
    Load,
    /// Pure render.
    Render,
    /// Input-event handling.
    Handle,
}

/// Sans-IO invocation order guard of one logical viewer component instance.
///
/// The guard has no engine, timer, or host transaction knowledge. It only
/// enforces strict serialization (WR-33) and completion of initial `load`
/// before `render` or `handle` (WR-34). A completion is recorded for both
/// success and error; failure policy such as placeholder rendering and
/// bounded re-creation belongs to the host.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ViewerInvocationOrder {
    active: Option<ViewerExport>,
    initial_load_completed: bool,
}

impl ViewerInvocationOrder {
    /// Creates a guard before the first viewer invocation.
    pub fn new() -> Self {
        Self::default()
    }

    /// The export currently in flight, when one exists.
    pub const fn active(&self) -> Option<ViewerExport> {
        self.active
    }

    /// Whether initial viewer `load` has completed with any result.
    pub const fn initial_load_completed(&self) -> bool {
        self.initial_load_completed
    }

    /// Begins one serialized viewer export invocation.
    ///
    /// # Errors
    ///
    /// [`WasmRuntimeError::InvocationBusy`] when another export is active,
    /// or [`WasmRuntimeError::ViewerLoadRequired`] when `render` or `handle`
    /// is requested before initial `load` completion.
    pub fn begin(&mut self, export: ViewerExport) -> Result<(), WasmRuntimeError> {
        if self.active.is_some() {
            return Err(WasmRuntimeError::InvocationBusy);
        }
        if export != ViewerExport::Load && !self.initial_load_completed {
            return Err(WasmRuntimeError::ViewerLoadRequired);
        }
        self.active = Some(export);
        Ok(())
    }

    /// Marks the active invocation successfully finished.
    ///
    /// # Errors
    ///
    /// [`WasmRuntimeError::NoActiveInvocation`] or
    /// [`WasmRuntimeError::InvocationMismatch`].
    pub fn finish_ok(&mut self, export: ViewerExport) -> Result<(), WasmRuntimeError> {
        self.finish(export)
    }

    /// Marks the active invocation finished with a guest error or trap.
    ///
    /// The ordering contract cares about completion, not success; host
    /// failure policy decides whether the component remains usable.
    ///
    /// # Errors
    ///
    /// [`WasmRuntimeError::NoActiveInvocation`] or
    /// [`WasmRuntimeError::InvocationMismatch`].
    pub fn finish_err(&mut self, export: ViewerExport) -> Result<(), WasmRuntimeError> {
        self.finish(export)
    }

    fn finish(&mut self, export: ViewerExport) -> Result<(), WasmRuntimeError> {
        let Some(active) = self.active else {
            return Err(WasmRuntimeError::NoActiveInvocation);
        };
        if active != export {
            return Err(WasmRuntimeError::InvocationMismatch);
        }
        self.active = None;
        if export == ViewerExport::Load {
            self.initial_load_completed = true;
        }
        Ok(())
    }
}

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
}

/// Completion outcome of one runner export invocation.
///
/// `AppError` is the declared error string of a WIT `result`. It exists only
/// for `init`, `load`, and `intent`; `state` returns bytes and has no
/// app-error outcome. `Trap` also represents exhaustion of memory, fuel, or
/// time and always closes this component-instance order guard.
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
    /// the only export allowed next.
    StartExportSucceeded,
    /// The start transaction's `state` read completed; the host must now
    /// decide the transaction outcome before any further export.
    StartStateRead,
    /// The initialization or recovery transaction succeeded; `intent` and
    /// non-transactional `state` may run.
    Ready,
    /// One `intent` export completed with success or app-error; exactly one
    /// post-intent `state` export must run next (WH-9).
    IntentCompleted,
    /// The post-intent `state` read completed; the host must explicitly
    /// finish the intent-transaction ordering boundary before another
    /// `intent` may begin.
    IntentStateRead,
    /// This component-instance order guard is closed and permits no calls.
    Closed,
}

/// Sans-IO invocation order guard of one runner component instance.
///
/// The guard enforces strict serialization (WR-33), exactly one first
/// `init` or `load` (WR-41), no `intent` before the host marks the
/// initialization or recovery transaction successful (WR-43), exactly one
/// post-intent `state` read (WH-9), and an explicit host-closed ordering
/// boundary before the next `intent` (WR-47). Validation, canonical state
/// comparison, commit or no-commit decisions, failure counts,
/// re-instantiation, and RPC responses remain host behavior.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RunnerInvocationOrder {
    active: Option<RunnerExport>,
    stage: RunnerStage,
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
    /// the guard (WH-34). A guest app-error in `intent` still requires the
    /// post-intent `state` read, so it moves to [`RunnerStage::IntentCompleted`].
    /// A trap closes the guard in every stage.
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
        let next = match (completion, export, self.stage) {
            (RunnerCompletion::Trap, _, _) => RunnerStage::Closed,
            (
                RunnerCompletion::Success,
                RunnerExport::Init | RunnerExport::Load,
                RunnerStage::Created,
            ) => RunnerStage::StartExportSucceeded,
            (RunnerCompletion::Success, RunnerExport::State, RunnerStage::StartExportSucceeded) => {
                RunnerStage::StartStateRead
            }
            (RunnerCompletion::Success, RunnerExport::Intent, RunnerStage::Ready) => {
                RunnerStage::IntentCompleted
            }
            (RunnerCompletion::Success, RunnerExport::State, RunnerStage::IntentCompleted) => {
                RunnerStage::IntentStateRead
            }
            (RunnerCompletion::Success, RunnerExport::State, RunnerStage::Ready) => {
                RunnerStage::Ready
            }
            (
                RunnerCompletion::AppError,
                RunnerExport::Init | RunnerExport::Load,
                RunnerStage::Created,
            ) => RunnerStage::Closed,
            (RunnerCompletion::AppError, RunnerExport::Intent, RunnerStage::Ready) => {
                RunnerStage::IntentCompleted
            }
            _ => return Err(WasmRuntimeError::InvalidRunnerCompletion),
        };
        self.active = None;
        self.stage = next;
        Ok(())
    }

    /// Marks the component instance dead outside a normal export completion.
    ///
    /// This is the host-observed `dead` failure class: the active invocation,
    /// if any, is abandoned and this component-instance guard closes. A host
    /// re-instantiation uses a fresh guard.
    pub fn mark_dead(&mut self) {
        self.active = None;
        self.stage = RunnerStage::Closed;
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
        Ok(())
    }

    /// Closes one post-intent ordering boundary after its mandatory `state`
    /// read and after the host finishes validation plus commit/no-commit
    /// processing.
    ///
    /// Calling this method is the host's explicit assertion that transaction
    /// processing is complete. This is only an ordering boundary. It
    /// deliberately carries no commit, no-commit, error, or host-failure
    /// outcome: the host decides from its transaction policy whether to reuse
    /// this component or discard it.
    ///
    /// # Errors
    ///
    /// [`WasmRuntimeError::RunnerIntentTransactionIncomplete`] unless the
    /// guard is exactly in [`RunnerStage::IntentStateRead`] with no active
    /// invocation.
    pub fn finish_intent_transaction(&mut self) -> Result<(), WasmRuntimeError> {
        if self.active.is_some() || self.stage != RunnerStage::IntentStateRead {
            return Err(WasmRuntimeError::RunnerIntentTransactionIncomplete);
        }
        self.stage = RunnerStage::Ready;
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
            (RunnerStage::Ready, RunnerExport::Intent | RunnerExport::State) => Ok(()),
            (RunnerStage::IntentCompleted, RunnerExport::State) => Ok(()),
            (RunnerStage::IntentCompleted, RunnerExport::Intent) => {
                Err(WasmRuntimeError::RunnerIntentStateRequired)
            }
            (RunnerStage::IntentStateRead, _) => {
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
