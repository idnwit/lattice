//! Wasmtime-generated host trait implementations for 1.1.0 capability
//! imports and shared host-port mediation used by 1.1.0 and 1.2.0.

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

fn fs_calls_allowed(state: &HostState) -> bool {
    matches!(
        state.call_kind,
        CallKind::Runner(
            runtime::RunnerExport::Init
                | runtime::RunnerExport::Load
                | runtime::RunnerExport::Intent
                | runtime::RunnerExport::ProcessEvent
                | runtime::RunnerExport::Query
        )
    )
}

impl HostState {
    fn process_denied(&self) -> Option<runtime::ProcessError> {
        if !process_calls_allowed(self) || self.process_host.is_none() {
            Some(runtime::ProcessError::NoGrant)
        } else {
            None
        }
    }

    pub(crate) fn host_process_spawn(
        &mut self,
        template: &str,
        size: runtime::Size,
    ) -> Result<runtime::ProcRef, runtime::ProcessError> {
        if let Some(error) = self.process_denied() {
            return Err(error);
        }
        let result = self
            .process_host
            .as_mut()
            .ok_or(runtime::ProcessError::NoGrant)?
            .spawn(template, size)?;
        result
            .validate()
            .map_err(|_| runtime::ProcessError::SpawnFailed)?;
        Ok(result)
    }

    pub(crate) fn host_process_write(
        &mut self,
        proc: runtime::ProcRef,
        bytes: &[u8],
    ) -> Result<(), runtime::ProcessError> {
        if let Some(error) = self.process_denied() {
            return Err(error);
        }
        runtime::validate_process_write(bytes).map_err(|_| runtime::ProcessError::WriteTooLarge)?;
        self.process_host
            .as_mut()
            .ok_or(runtime::ProcessError::NoGrant)?
            .write(proc, bytes)
    }

    pub(crate) fn host_process_resize(
        &mut self,
        proc: runtime::ProcRef,
        size: runtime::Size,
    ) -> Result<(), runtime::ProcessError> {
        if let Some(error) = self.process_denied() {
            return Err(error);
        }
        self.process_host
            .as_mut()
            .ok_or(runtime::ProcessError::NoGrant)?
            .resize(proc, size)
    }

    pub(crate) fn host_process_signal(
        &mut self,
        proc: runtime::ProcRef,
        signal: runtime::Signal,
    ) -> Result<(), runtime::ProcessError> {
        if let Some(error) = self.process_denied() {
            return Err(error);
        }
        self.process_host
            .as_mut()
            .ok_or(runtime::ProcessError::NoGrant)?
            .signal(proc, signal)
    }

    pub(crate) fn host_process_finish(&mut self) -> Result<(), runtime::ProcessError> {
        if let Some(error) = self.process_denied() {
            return Err(error);
        }
        self.process_host
            .as_mut()
            .ok_or(runtime::ProcessError::NoGrant)?
            .finish()
    }

    pub(crate) fn host_settings_snapshot(&mut self) -> Vec<u8> {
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

    pub(crate) fn host_effect(&mut self, method: &str, payload: &[u8]) -> Result<(), String> {
        // WR-62, EF-28: `render`, `load`, and `settings-changed` have no effects.
        if !matches!(
            self.call_kind,
            CallKind::Viewer(runtime::ViewerExport::Handle | runtime::ViewerExport::QueryResult)
        ) {
            return Err("effects are only allowed from handle and query-result".to_owned());
        }
        runtime::validate_effect_call(method, payload).map_err(str::to_owned)?;
        let Some(host) = self.viewer_host.as_mut() else {
            return Err("no viewer host".to_owned());
        };
        host.effect(method, payload)
            .map_err(|error| bound_error(&error))
    }

    pub(crate) fn host_query(&mut self, method: &str, payload: &[u8]) -> Result<(), String> {
        // WR-62: `load`, `handle`, and `query-result` may queue a query.
        if !matches!(
            self.call_kind,
            CallKind::Viewer(
                runtime::ViewerExport::Load
                    | runtime::ViewerExport::Handle
                    | runtime::ViewerExport::QueryResult
            )
        ) {
            return Err("queries are only allowed from load, handle, and query-result".to_owned());
        }
        if runtime::validate_query_call(method, payload).is_err() {
            return Err("invalid query request".to_owned());
        }
        if self.pending_query.is_some() {
            return Err("query already pending".to_owned());
        }
        let Some(host) = self.viewer_host.as_mut() else {
            return Err("no viewer host".to_owned());
        };
        host.query(method, payload)
            .map_err(|error| bound_error(&error))?;
        self.pending_query = Some(crate::store::PendingQuery {
            method: method.to_owned(),
            payload: payload.to_vec(),
        });
        Ok(())
    }

    fn fs_guard(&self) -> Result<(), runtime::FsError> {
        if !fs_calls_allowed(self) || self.fs_host.is_none() {
            return Err(runtime::FsError::Denied);
        }
        Ok(())
    }

    pub(crate) fn host_fs_read_dir(
        &mut self,
        path: &runtime::RelPath,
    ) -> Result<runtime::DirListing, runtime::FsError> {
        self.fs_guard()?;
        self.fs_host
            .as_mut()
            .ok_or(runtime::FsError::Denied)?
            .read_dir(path)
    }

    pub(crate) fn host_fs_stat(
        &mut self,
        path: &runtime::RelPath,
    ) -> Result<runtime::FsEntry, runtime::FsError> {
        self.fs_guard()?;
        self.fs_host
            .as_mut()
            .ok_or(runtime::FsError::Denied)?
            .stat(path)
    }

    pub(crate) fn host_fs_read_text(
        &mut self,
        path: &runtime::RelPath,
    ) -> Result<String, runtime::FsError> {
        self.fs_guard()?;
        let text = self
            .fs_host
            .as_mut()
            .ok_or(runtime::FsError::Denied)?
            .read_text(path)?;
        if runtime::validate_read_text(&text).is_err() {
            return Err(runtime::FsError::TooLarge);
        }
        Ok(text)
    }
}

impl wit_process::Host for HostState {
    fn spawn(&mut self, template: WitString, size: WitSize) -> Result<WitProcRef, WitProcError> {
        let size = runtime_size(size)?;
        let result = self
            .host_process_spawn(&template, size)
            .map_err(wit_proc_error)?;
        Ok(wit_proc_ref(result))
    }

    fn write(&mut self, proc: WitProcRef, bytes: Vec<u8>) -> Result<(), WitProcError> {
        let proc = validate_wit_proc_ref(proc)?;
        self.host_process_write(proc, &bytes)
            .map_err(wit_proc_error)
    }

    fn resize(&mut self, proc: WitProcRef, size: WitSize) -> Result<(), WitProcError> {
        let proc = validate_wit_proc_ref(proc)?;
        let size = runtime_size(size)?;
        self.host_process_resize(proc, size).map_err(wit_proc_error)
    }

    fn signal(&mut self, proc: WitProcRef, signal: WitSignal) -> Result<(), WitProcError> {
        let proc = validate_wit_proc_ref(proc)?;
        self.host_process_signal(proc, runtime_signal(signal))
            .map_err(wit_proc_error)
    }

    fn finish(&mut self) -> Result<(), WitProcError> {
        self.host_process_finish().map_err(wit_proc_error)
    }
}

impl wit_settings::Host for HostState {
    fn settings_snapshot(&mut self) -> Vec<u8> {
        self.host_settings_snapshot()
    }
}

impl wit_effects::Host for HostState {
    fn effect(&mut self, method: WitString, payload: Vec<u8>) -> Result<(), WitString> {
        self.host_effect(&method, &payload)
    }
}

impl wit_query::Host for HostState {
    fn query(&mut self, method: WitString, payload: Vec<u8>) -> Result<(), WitString> {
        self.host_query(&method, &payload)
    }
}

pub(crate) fn bound_error(error: &str) -> String {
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
