use lattice_proc_ipc::{
    EntryKind, Epoch, ExitStatus, MAX_SPAWN_ARG_BYTES, MAX_SPAWN_ARGS, ProcId, ProcRef,
    ProcessInfo, Size, SpawnSpec, TemplateName,
};

use crate::PROC_SLOTS;
use crate::error::StateError;
use crate::journal::{Journal, PROC_OUTPUT_CHUNK_MAX_BYTES};
use crate::record::RetainedRecord;

/// One recorded process of a journal. `pid`, `pgid`, and `session` are equal
/// at spawn because every child starts in a new POSIX session and process
/// group (LP-30).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessRecord {
    proc: ProcId,
    epoch: Epoch,
    template: TemplateName,
    pid: u32,
    pgid: u32,
    session: u32,
    size: Size,
    exit: Option<ExitStatus>,
}

impl ProcessRecord {
    /// The process id.
    pub fn proc(&self) -> ProcId {
        self.proc
    }

    /// The process-session epoch.
    pub fn epoch(&self) -> Epoch {
        self.epoch
    }

    /// The process reference pair.
    pub fn proc_ref(&self) -> ProcRef {
        ProcRef::new(self.proc, self.epoch)
    }

    /// The stored template name.
    pub fn template(&self) -> &TemplateName {
        &self.template
    }

    /// The OS pid.
    pub fn pid(&self) -> u32 {
        self.pid
    }

    /// The recorded process group id, equal to the pid at spawn.
    pub fn pgid(&self) -> u32 {
        self.pgid
    }

    /// The recorded POSIX session id, equal to the pid at spawn.
    pub fn session(&self) -> u32 {
        self.session
    }

    /// The current PTY size.
    pub fn size(&self) -> Size {
        self.size
    }

    /// The exit status once the process ended.
    pub fn exit(&self) -> Option<ExitStatus> {
        self.exit
    }

    /// Whether the process has no exit record yet.
    pub fn is_live(&self) -> bool {
        self.exit.is_none()
    }

    pub(crate) fn to_info(&self) -> ProcessInfo {
        ProcessInfo::new(
            self.proc,
            self.epoch,
            self.template.clone(),
            self.pid,
            self.size,
            self.exit,
        )
    }
}

impl Journal {
    /// Validates a spawn request in LP-31 order and returns the parsed size
    /// and template name without recording anything.
    pub(crate) fn validate_spawn(
        &self,
        spec: &SpawnSpec,
    ) -> Result<(Size, TemplateName), StateError> {
        if self.closing.is_some() {
            return Err(StateError::Closing);
        }
        validate_argv(spec.argv())?;
        let size = Size::try_new(spec.cols(), spec.rows()).map_err(|_| StateError::InvalidSize)?;
        if self.procs.len() >= PROC_SLOTS {
            return Err(StateError::SpawnSlots);
        }
        if self.procs.contains_key(&spec.proc()) {
            return Err(StateError::SpawnDuplicate);
        }
        let epoch = spec.epoch();
        if self.procs.values().any(|record| record.epoch >= epoch) {
            return Err(StateError::StaleEpoch);
        }
        let template = TemplateName::try_new(spec.template().to_owned())
            .map_err(|_| StateError::InvalidTemplate)?;
        Ok((size, template))
    }

    /// Records a spawn after LP-31 validation in its listed order.
    pub(crate) fn spawn(&mut self, spec: &SpawnSpec, pid: u32) -> Result<ProcessInfo, StateError> {
        let (size, template) = self.validate_spawn(spec)?;
        let record = ProcessRecord {
            proc: spec.proc(),
            epoch: spec.epoch(),
            template,
            pid,
            pgid: pid,
            session: pid,
            size,
            exit: None,
        };
        let info = record.to_info();
        self.procs.insert(spec.proc(), record);
        Ok(info)
    }

    /// The live record for `proc_ref`, or the LP-34 error.
    pub(crate) fn live_process(&self, proc_ref: ProcRef) -> Result<&ProcessRecord, StateError> {
        let Some(record) = self.procs.get(&proc_ref.proc()) else {
            return Err(StateError::NoSuchProc);
        };
        if record.epoch != proc_ref.epoch() {
            return Err(StateError::StaleEpoch);
        }
        if record.exit.is_some() {
            return Err(StateError::NoSuchProc);
        }
        Ok(record)
    }

    /// Appends one output record for a live process; empty output is skipped.
    pub(crate) fn append_output(
        &mut self,
        proc_ref: ProcRef,
        bytes: Vec<u8>,
    ) -> Result<Option<RetainedRecord>, StateError> {
        self.live_process(proc_ref)?;
        if bytes.is_empty() {
            return Ok(None);
        }
        if bytes.len() > PROC_OUTPUT_CHUNK_MAX_BYTES {
            return Err(StateError::OutputTooLarge);
        }
        self.append(proc_ref, EntryKind::Output { bytes })
    }

    /// Marks a live process exited and appends its exit record.
    pub(crate) fn append_exit(
        &mut self,
        proc_ref: ProcRef,
        status: ExitStatus,
    ) -> Result<RetainedRecord, StateError> {
        self.live_process(proc_ref)?;
        let record = self
            .append(proc_ref, EntryKind::Exit { status })?
            .ok_or(StateError::Corrupt)?;
        let process = self
            .procs
            .get_mut(&proc_ref.proc())
            .ok_or(StateError::Corrupt)?;
        process.exit = Some(status);
        Ok(record)
    }

    /// Updates a live process PTY size and appends one resize record.
    pub(crate) fn resize(
        &mut self,
        proc_ref: ProcRef,
        size: Size,
    ) -> Result<RetainedRecord, StateError> {
        self.live_process(proc_ref)?;
        Size::try_new(size.cols(), size.rows()).map_err(|_| StateError::InvalidSize)?;
        let record = self
            .append(proc_ref, EntryKind::Resize { size })?
            .ok_or(StateError::Corrupt)?;
        let process = self
            .procs
            .get_mut(&proc_ref.proc())
            .ok_or(StateError::Corrupt)?;
        process.size = size;
        Ok(record)
    }
}

fn validate_argv(argv: &[String]) -> Result<(), StateError> {
    if argv.is_empty() || argv.len() > MAX_SPAWN_ARGS {
        return Err(StateError::InvalidArgv);
    }
    if argv.iter().any(|arg| arg.len() > MAX_SPAWN_ARG_BYTES) {
        return Err(StateError::InvalidArgv);
    }
    Ok(())
}
