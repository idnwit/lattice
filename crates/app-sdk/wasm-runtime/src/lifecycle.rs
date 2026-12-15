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
    /// 1.1.0 settings-snapshot cache refresh.
    SettingsChanged,
    /// 1.1.0 query response delivery.
    QueryResult,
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
