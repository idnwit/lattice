//! Wasmtime-generated host trait implementations for 1.1.0 capability
//! imports. Every call is routed through the engine's narrow host ports.

use lattice_wasm_runtime as runtime;
use wasmtime::component::__internal::String as WitString;

use crate::bindings::runner_bindings_v1_1::lattice::app::process_host as wit_process;
use crate::bindings::runner_bindings_v1_1::lattice::app::types as runner_types;
use crate::bindings::viewer_bindings_v1_1::lattice::app::{
    effects_host as wit_effects, query_host as wit_query, settings_host as wit_settings,
    types as viewer_types,
};
use crate::host::ProcessTransactionMode;
use crate::store::{CallKind, HostState};

type WitProcRef = runner_types::ProcRef;
type WitSize = runner_types::Size;
type WitSignal = runner_types::Signal;
type WitProcError = runner_types::ProcError;

impl runner_types::Host for HostState {}
impl viewer_types::Host for HostState {}

fn wit_proc_error(error: runtime::ProcessError) -> WitProcError {
    match error {
        runtime::ProcessError::NoGrant => WitProcError::NoGrant,
        runtime::ProcessError::UnknownTemplate => WitProcError::UnknownTemplate,
        runtime::ProcessError::InvalidTemplate => WitProcError::InvalidTemplate,
        runtime::ProcessError::UnknownProc => WitProcError::UnknownProc,
        runtime::ProcessError::StaleEpoch => WitProcError::StaleEpoch,
        runtime::ProcessError::SizeOutOfRange => WitProcError::SizeOutOfRange,
        runtime::ProcessError::WriteTooLarge => WitProcError::WriteTooLarge,
        runtime::ProcessError::InputFull => WitProcError::InputFull,
        runtime::ProcessError::SpawnFailed => WitProcError::SpawnFailed,
        runtime::ProcessError::LimitReached => WitProcError::LimitReached,
        runtime::ProcessError::Closing => WitProcError::Closing,
        runtime::ProcessError::ProcessGone => WitProcError::ProcessGone,
    }
}

fn wit_proc_ref(proc: runtime::ProcRef) -> WitProcRef {
    WitProcRef {
        proc: proc.proc(),
        epoch: proc.epoch(),
    }
}

fn validate_wit_proc_ref(proc: WitProcRef) -> Result<runtime::ProcRef, WitProcError> {
    if proc.proc == 0 {
        return Err(WitProcError::UnknownProc);
    }
    if proc.epoch == 0 {
        return Err(WitProcError::StaleEpoch);
    }
    runtime::ProcRef::try_new(proc.proc, proc.epoch).map_err(|_| WitProcError::UnknownProc)
}

fn runtime_size(size: WitSize) -> Result<runtime::Size, WitProcError> {
    runtime::Size::try_new(size.cols, size.rows).map_err(|_| WitProcError::SizeOutOfRange)
}

fn runtime_signal(signal: WitSignal) -> runtime::Signal {
    match signal {
        WitSignal::Hup => runtime::Signal::Hup,
        WitSignal::Int => runtime::Signal::Int,
        WitSignal::Term => runtime::Signal::Term,
        WitSignal::Kill => runtime::Signal::Kill,
        WitSignal::Quit => runtime::Signal::Quit,
        WitSignal::Usr1 => runtime::Signal::Usr1,
        WitSignal::Usr2 => runtime::Signal::Usr2,
        WitSignal::Cont => runtime::Signal::Cont,
        WitSignal::Stop => runtime::Signal::Stop,
    }
}

fn process_calls_allowed(state: &HostState) -> bool {
    match state.call_kind {
        CallKind::Runner(
            runtime::RunnerExport::Init
            | runtime::RunnerExport::Intent
            | runtime::RunnerExport::ProcessEvent,
        ) => {
            state.has_process_transaction(ProcessTransactionMode::Live)
                || state.has_process_transaction(ProcessTransactionMode::Replay)
        }
        CallKind::Runner(runtime::RunnerExport::Query) => {
            state.has_process_transaction(ProcessTransactionMode::Discard)
        }
        _ => false,
    }
}

impl HostState {
    fn process_denied(&self) -> Option<WitProcError> {
        if !process_calls_allowed(self) || self.process_host.is_none() {
            Some(WitProcError::NoGrant)
        } else {
            None
        }
    }
}

impl wit_process::Host for HostState {
    fn spawn(&mut self, template: WitString, size: WitSize) -> Result<WitProcRef, WitProcError> {
        if let Some(error) = self.process_denied() {
            return Err(error);
        }
        let size = runtime_size(size)?;
        let result = self
            .process_host
            .as_mut()
            .ok_or(WitProcError::NoGrant)?
            .spawn(&template, size)
            .map_err(wit_proc_error)?;
        result.validate().map_err(|_| WitProcError::SpawnFailed)?;
        Ok(wit_proc_ref(result))
    }

    fn write(&mut self, proc: WitProcRef, bytes: Vec<u8>) -> Result<(), WitProcError> {
        if let Some(error) = self.process_denied() {
            return Err(error);
        }
        let proc = validate_wit_proc_ref(proc)?;
        runtime::validate_process_write(&bytes).map_err(|_| WitProcError::WriteTooLarge)?;
        self.process_host
            .as_mut()
            .ok_or(WitProcError::NoGrant)?
            .write(proc, &bytes)
            .map_err(wit_proc_error)
    }

    fn resize(&mut self, proc: WitProcRef, size: WitSize) -> Result<(), WitProcError> {
        if let Some(error) = self.process_denied() {
            return Err(error);
        }
        let proc = validate_wit_proc_ref(proc)?;
        let size = runtime_size(size)?;
        self.process_host
            .as_mut()
            .ok_or(WitProcError::NoGrant)?
            .resize(proc, size)
            .map_err(wit_proc_error)
    }

    fn signal(&mut self, proc: WitProcRef, signal: WitSignal) -> Result<(), WitProcError> {
        if let Some(error) = self.process_denied() {
            return Err(error);
        }
        let proc = validate_wit_proc_ref(proc)?;
        self.process_host
            .as_mut()
            .ok_or(WitProcError::NoGrant)?
            .signal(proc, runtime_signal(signal))
            .map_err(wit_proc_error)
    }

    fn finish(&mut self) -> Result<(), WitProcError> {
        if let Some(error) = self.process_denied() {
            return Err(error);
        }
        self.process_host
            .as_mut()
            .ok_or(WitProcError::NoGrant)?
            .finish()
            .map_err(wit_proc_error)
    }
}

impl wit_settings::Host for HostState {
    fn settings_snapshot(&mut self) -> Vec<u8> {
        if self.call_kind != CallKind::Viewer(runtime::ViewerExport::SettingsChanged) {
            self.snapshot_failed = true;
            return Vec::new();
        }
        let Some(host) = self.viewer_host.as_mut() else {
            self.snapshot_failed = true;
            return Vec::new();
        };
        let snapshot = host.settings_snapshot();
        if runtime::validate_settings_snapshot_bytes(&snapshot).is_err() {
            self.snapshot_failed = true;
            return Vec::new();
        }
        snapshot
    }
}

impl wit_effects::Host for HostState {
    fn effect(&mut self, method: WitString, payload: Vec<u8>) -> Result<(), WitString> {
        if self.call_kind != CallKind::Viewer(runtime::ViewerExport::Handle) {
            return Err("effects are only allowed from handle".to_owned());
        }
        runtime::validate_effect_call(&method, &payload).map_err(str::to_owned)?;
        let Some(host) = self.viewer_host.as_mut() else {
            return Err("no viewer host".to_owned());
        };
        host.effect(&method, &payload)
            .map_err(|error| bound_error(&error))
    }
}

impl wit_query::Host for HostState {
    fn query(&mut self, method: WitString, payload: Vec<u8>) -> Result<(), WitString> {
        if self.call_kind != CallKind::Viewer(runtime::ViewerExport::Handle) {
            return Err("queries are only allowed from handle".to_owned());
        }
        if runtime::validate_query_call(&method, &payload).is_err() {
            return Err("invalid query request".to_owned());
        }
        if self.pending_query.is_some() {
            return Err("query already pending".to_owned());
        }
        let Some(host) = self.viewer_host.as_mut() else {
            return Err("no viewer host".to_owned());
        };
        host.query(&method, &payload)
            .map_err(|error| bound_error(&error))?;
        self.pending_query = Some(crate::store::PendingQuery { method, payload });
        Ok(())
    }
}

fn bound_error(error: &str) -> String {
    let limit = runtime::MAX_ERROR_BYTES;
    if error.len() <= limit {
        return error.to_owned();
    }
    let mut end = limit;
    while !error.is_char_boundary(end) {
        end -= 1;
    }
    error[..end].to_owned()
}
