#![doc = include_str!("../README.md")]

mod directory;
mod error;
mod facts;
mod host;
mod package;
mod process;
mod reconcile;
mod runner;
mod slot;
mod state_batch;
mod status;

pub use directory::{InstancePhase, worker_instance_record};
pub use error::{AppHostError, CloseError, CreateError};
pub use facts::{CreationFact, CreationFactError, CreationFactSink, FactStoreError, PaneRestore};
pub use host::{ActionOutcome, AppHost, ProcessEventOutcome, ReconnectInstances, ReconnectOutcome};
pub use package::{AppPackage, DesiredPackage};
pub use process::{
    PaneCloseMode, ProcessEntry, ProcessRecord, ProcessRecovery, ProcessRecoverySource,
};
pub use reconcile::{
    Actual, ActualInstance, CloseRefusal, CreateRefusal, Desired, DesiredApp, HostAction,
    ProjectId, StopReason, desired, pane_iid, plan, plan_create, plan_last_placement_closed,
    scoped_iid,
};
pub use runner::{RunnerContext, RunnerDriver, RunnerFactory};
pub use status::InstanceStatus;

#[cfg(test)]
mod tests;
