//! Legacy process capability host trait implementation of the 1.3 world.

use super::*;

// Legacy process-host import of the 1.3.0 runner world ---------------------

fn wit_proc_error(error: runtime::ProcessError) -> wit::ProcError {
    match error {
        runtime::ProcessError::NoGrant => wit::ProcError::NoGrant,
        runtime::ProcessError::UnknownTemplate => wit::ProcError::UnknownTemplate,
        runtime::ProcessError::InvalidTemplate => wit::ProcError::InvalidTemplate,
        runtime::ProcessError::UnknownProc => wit::ProcError::UnknownProc,
        runtime::ProcessError::StaleEpoch => wit::ProcError::StaleEpoch,
        runtime::ProcessError::SizeOutOfRange => wit::ProcError::SizeOutOfRange,
        runtime::ProcessError::WriteTooLarge => wit::ProcError::WriteTooLarge,
        runtime::ProcessError::InputFull => wit::ProcError::InputFull,
        runtime::ProcessError::SpawnFailed => wit::ProcError::SpawnFailed,
        runtime::ProcessError::LimitReached => wit::ProcError::LimitReached,
        runtime::ProcessError::Closing => wit::ProcError::Closing,
        runtime::ProcessError::ProcessGone => wit::ProcError::ProcessGone,
    }
}

fn runtime_proc_ref(proc: wit::ProcRef) -> Result<runtime::ProcRef, wit::ProcError> {
    if proc.proc == 0 {
        return Err(wit::ProcError::UnknownProc);
    }
    if proc.epoch == 0 {
        return Err(wit::ProcError::StaleEpoch);
    }
    runtime::ProcRef::try_new(proc.proc, proc.epoch).map_err(|_| wit::ProcError::UnknownProc)
}

fn runtime_size_wit(size: wit::Size) -> Result<runtime::Size, wit::ProcError> {
    runtime::Size::try_new(size.cols, size.rows).map_err(|_| wit::ProcError::SizeOutOfRange)
}

fn runtime_signal_wit(signal: wit::Signal) -> runtime::Signal {
    match signal {
        wit::Signal::Hup => runtime::Signal::Hup,
        wit::Signal::Int => runtime::Signal::Int,
        wit::Signal::Term => runtime::Signal::Term,
        wit::Signal::Kill => runtime::Signal::Kill,
        wit::Signal::Quit => runtime::Signal::Quit,
        wit::Signal::Usr1 => runtime::Signal::Usr1,
        wit::Signal::Usr2 => runtime::Signal::Usr2,
        wit::Signal::Cont => runtime::Signal::Cont,
        wit::Signal::Stop => runtime::Signal::Stop,
    }
}

impl AsyncHostState {
    fn process_denied(&self) -> Option<runtime::ProcessError> {
        let allowed = match self.call_kind {
            crate::store::CallKind::Runner(
                runtime::RunnerExport::Init
                | runtime::RunnerExport::Intent
                | runtime::RunnerExport::Tick
                | runtime::RunnerExport::ProcessEvent,
            ) => {
                self.has_process_transaction(crate::host::ProcessTransactionMode::Live)
                    || self.has_process_transaction(crate::host::ProcessTransactionMode::Replay)
            }
            crate::store::CallKind::Runner(runtime::RunnerExport::Query) => {
                self.has_process_transaction(crate::host::ProcessTransactionMode::Discard)
            }
            _ => false,
        };
        if !allowed || self.process_host.is_none() {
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
        self.process_host
            .as_mut()
            .ok_or(runtime::ProcessError::NoGrant)?
            .spawn(template, size)
    }

    pub(crate) fn host_process_write(
        &mut self,
        proc: runtime::ProcRef,
        bytes: &[u8],
    ) -> Result<(), runtime::ProcessError> {
        if let Some(error) = self.process_denied() {
            return Err(error);
        }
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
}

impl wit_process::Host for AsyncHostState {
    fn spawn(&mut self, template: String, size: wit::Size) -> Result<wit::ProcRef, wit::ProcError> {
        let size = runtime_size_wit(size)?;
        let proc = self
            .host_process_spawn(&template, size)
            .map_err(wit_proc_error)?;
        Ok(wit::ProcRef {
            proc: proc.proc(),
            epoch: proc.epoch(),
        })
    }

    fn write(&mut self, proc: wit::ProcRef, bytes: Vec<u8>) -> Result<(), wit::ProcError> {
        let proc = runtime_proc_ref(proc)?;
        self.host_process_write(proc, &bytes)
            .map_err(wit_proc_error)
    }

    fn resize(&mut self, proc: wit::ProcRef, size: wit::Size) -> Result<(), wit::ProcError> {
        let proc = runtime_proc_ref(proc)?;
        let size = runtime_size_wit(size)?;
        self.host_process_resize(proc, size).map_err(wit_proc_error)
    }

    fn signal(&mut self, proc: wit::ProcRef, signal: wit::Signal) -> Result<(), wit::ProcError> {
        let proc = runtime_proc_ref(proc)?;
        self.host_process_signal(proc, runtime_signal_wit(signal))
            .map_err(wit_proc_error)
    }

    fn finish(&mut self) -> Result<(), wit::ProcError> {
        self.host_process_finish().map_err(wit_proc_error)
    }
}
