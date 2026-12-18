//! Process daemon attachment, event intake, close/wait/drop workers, placement
//! pruning, and live journal subscriptions (LD-28 to LD-30, PR-54 to PR-59,
//! IDR-27/29, WSPC-43).

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::Instant;

use lattice_app_host::{PaneCloseMode, ReconnectInstances, ReconnectOutcome};
use lattice_proc_host::{ProcMessage, ProcService, journal_from_iid, resolve_worker_shell};
use lattice_proc_ipc::{CloseMode, Offset};
use lattice_wasm_runtime::PROC_HOST_QUEUE_LEN;
use lattice_workspace::InstanceId;

use crate::error::RuntimeError;
use crate::runtime::WorkerRuntime;
use crate::workspace::PruneOutcome;
use lattice_package_cache::PackageStore;

use super::proc_convert::{SocketRecoverySource, host_recovery, proc_error, process_event};
use super::proc_reconnect::ReconnectFailure;

impl<S: PackageStore> WorkerRuntime<S> {
    /// Connects to the default `latticed-proc` socket under `data_dir`,
    /// validates the handshake, reads retained journal snapshots, and wires
    /// the daemon process host into future runner instantiations (LD-28).
    ///
    /// # Errors
    ///
    /// [`RuntimeError::Proc`] when the socket, handshake, or journal list is
    /// unavailable, or a snapshot cannot be decoded.
    pub fn attach_proc_daemon(&mut self, data_dir: &Path) -> Result<(), RuntimeError> {
        let socket = lattice_proc_host::default_proc_socket(data_dir);
        self.attach_proc_socket(socket)?;
        self.apps
            .host_mut()
            .set_worker_scratch_root(data_dir.join("instances"));
        Ok(())
    }

    /// Like [`Self::attach_proc_daemon`] but with an explicit daemon socket
    /// path, for callers that resolve LP-8 paths themselves.
    ///
    /// # Errors
    ///
    /// [`RuntimeError::Proc`] when the socket, handshake, or journal list is
    /// unavailable, or a snapshot cannot be decoded.
    pub fn attach_proc_socket(&mut self, socket: std::path::PathBuf) -> Result<(), RuntimeError> {
        let mut service =
            ProcService::connect(socket.clone(), PROC_HOST_QUEUE_LEN).map_err(proc_error)?;
        let snapshots = service.recovery_snapshots().map_err(proc_error)?;
        let mut recoveries = BTreeMap::new();
        for (iid, snapshot) in &snapshots {
            let recovery = host_recovery(snapshot)?;
            recoveries.insert(iid.clone(), recovery);
        }
        self.apps.host_mut().set_process_recoveries(recoveries);
        self.apps
            .host_mut()
            .set_process_recovery_source(Box::new(SocketRecoverySource::new(socket.clone())));
        self.wiring
            .set_process(socket.clone(), resolve_worker_shell());
        self.proc_socket = Some(socket);
        self.proc = Some(service);
        self.proc_reconnect.succeed();
        self.proc_snapshots = snapshots;
        self.local_work = true;
        Ok(())
    }

    /// Requests an explicit kill of one pane-mode instance (PR-31): commits
    /// phase `closing` and lets the runtime send daemon kill/wait/drop.
    ///
    /// # Errors
    ///
    /// The host close refusal or host failure of `begin_pane_kill`.
    pub fn kill_pane_instance(&mut self, iid: &str) -> Result<(), lattice_app_host::CloseError> {
        let _closed = self.apps.host_mut().begin_pane_kill(iid)?;
        self.local_work = true;
        Ok(())
    }

    /// Enqueues journal events into the per-instance FIFO and handles control
    /// messages. Each pump drains process events available before
    /// [`lattice_app_service::AppService::pump`] collects that pump's intents,
    /// preserving journal sequence order; intents and events then share the
    /// bounded per-instance FIFO (WH-54, PR-54). A full instance queue pauses
    /// reading from the shared proc channel so subscription threads block on
    /// their bounded channel; messages for other instances behind that head
    /// stay queued until a later pump drains the full instance.
    pub(super) fn pump_proc_messages(&mut self, now: Instant) {
        while let Some(message) = self.proc.as_mut().and_then(ProcService::peek).cloned() {
            match message {
                ProcMessage::Event(event) => {
                    let Some((iid, event)) = process_event(event) else {
                        self.pop_proc_message();
                        continue;
                    };
                    if !self.apps.can_accept_process_event(&iid) {
                        break;
                    }
                    self.pop_proc_message();
                    self.apps.enqueue_process_event(iid, event);
                }
                ProcMessage::Disconnected { iid } => {
                    self.pop_proc_message();
                    self.handle_subscription_disconnected(&iid, now);
                    if self.proc.is_none() {
                        return;
                    }
                }
                ProcMessage::SubscriptionUnavailable { iid } => {
                    self.pop_proc_message();
                    if let Some(proc) = self.proc.as_mut() {
                        proc.cancel_subscription(&iid);
                    }
                    self.proc_subscribed.remove(&iid);
                    self.subscription_retry.defer(now);
                }
                ProcMessage::Closed { iid, ok } => {
                    self.pop_proc_message();
                    self.finish_closed(&iid, ok, now);
                }
            }
        }
    }

    fn pop_proc_message(&mut self) {
        if let Some(proc) = self.proc.as_mut() {
            let _popped = proc.pop();
        }
    }

    fn handle_subscription_disconnected(&mut self, iid: &str, now: Instant) {
        self.proc_subscribed.remove(iid);
        let Some(proc) = self.proc.as_mut() else {
            return;
        };
        if !proc.ping() {
            self.begin_proc_reconnect(now);
            return;
        }
        proc.cancel_subscription(iid);
        self.subscription_retry.defer(now);
    }

    /// Retries reconnecting to `latticed-proc` with bounded exponential backoff
    /// after the IPC connection dropped while running (LD-29, LD-30, IDR-27).
    pub(super) fn pump_proc_reconnect(&mut self, now: Instant) {
        if !self.proc_reconnect.due(now) {
            return;
        }
        let Some(socket) = self.proc_socket.clone() else {
            self.proc_reconnect.record_failure(now);
            self.fail_proc_daemon();
            return;
        };
        match self.try_reconnect_proc(&socket) {
            Ok(_outcome) => {
                self.proc_reconnect.succeed();
            }
            Err(_) => {
                if self.proc_reconnect.record_failure(now) == ReconnectFailure::Exhausted {
                    self.fail_proc_daemon();
                }
            }
        }
    }

    fn try_reconnect_proc(&mut self, socket: &Path) -> Result<ReconnectOutcome, RuntimeError> {
        let mut service =
            ProcService::connect(socket.to_path_buf(), PROC_HOST_QUEUE_LEN).map_err(proc_error)?;
        let snapshots = service.recovery_snapshots().map_err(proc_error)?;
        let mut recoveries = BTreeMap::new();
        for (iid, snapshot) in &snapshots {
            recoveries.insert(iid.clone(), host_recovery(snapshot)?);
        }
        self.apps
            .host_mut()
            .set_process_recoveries(recoveries.clone());
        let outcome = match self
            .apps
            .host_mut()
            .reconnect_process_instances(&recoveries)
        {
            ReconnectInstances::Completed(outcome) => outcome,
            ReconnectInstances::DaemonUnavailable => {
                self.apps.host_mut().suspend_process_runners();
                return Err(RuntimeError::Proc("proc_host.reconnect_lost".to_owned()));
            }
        };
        self.proc = Some(service);
        self.proc_snapshots = snapshots;
        self.local_work = true;
        Ok(outcome)
    }

    /// Retries retained finish transitions and launches per-instance daemon
    /// close/wait/drop workers (PR-29 to PR-31, PR-58).
    pub(super) fn start_pending_proc_closes(&mut self, now: Instant) {
        self.apps.host_mut().retry_pending_finishes();
        if self.proc_reconnect.is_pending() {
            return;
        }
        let pending = self.apps.host_mut().take_pending_proc_closes();
        if self.proc.is_none() {
            // Daemon loss is unrecoverable: complete close/wait/drop locally so
            // closing records and placements never stick (IDR-27, PR-29, PR-30).
            for (iid, _mode) in pending {
                let _finished = self.apps.host_mut().finish_close(&iid);
            }
            return;
        }
        let mut requeue = Vec::new();
        for (iid, mode) in pending {
            if self.proc_reconnect.is_pending() {
                self.apps.host_mut().requeue_proc_close(&iid);
                continue;
            }
            if let Some(skipped) = self.start_proc_close(iid, mode, now) {
                requeue.push(skipped);
            }
        }
        let deferred = !requeue.is_empty();
        for iid in requeue {
            self.apps.host_mut().requeue_proc_close(&iid);
        }
        if !deferred && self.proc_closing.is_empty() {
            self.proc_close_retry.clear();
        }
    }

    fn start_proc_close(
        &mut self,
        iid: InstanceId,
        mode: PaneCloseMode,
        now: Instant,
    ) -> Option<InstanceId> {
        let key = iid.as_str().to_owned();
        if let Some(existing) = self.proc_closing.get(&key) {
            if *existing == PaneCloseMode::Kill || mode == PaneCloseMode::Close {
                return None;
            }
            return self.upgrade_proc_close(iid, key, now);
        }
        if self.proc_close_retry.blocked(now) {
            return Some(iid);
        }
        let journal = journal_from_iid(&key)?;
        let proc = self.proc.as_mut()?;
        let close_mode = match mode {
            PaneCloseMode::Close => CloseMode::Close,
            PaneCloseMode::Kill => CloseMode::Kill,
        };
        if proc
            .close_journal_async(key.clone(), journal, close_mode)
            .is_ok()
        {
            self.proc_closing.insert(key, mode);
            self.proc_close_retry.clear();
            None
        } else {
            self.proc_close_retry.defer(now);
            Some(iid)
        }
    }

    fn upgrade_proc_close(
        &mut self,
        iid: InstanceId,
        key: String,
        now: Instant,
    ) -> Option<InstanceId> {
        let journal = journal_from_iid(&key)?;
        let proc = self.proc.as_mut()?;
        if proc.upgrade_close(journal, CloseMode::Kill).is_ok() {
            self.proc_closing.insert(key, PaneCloseMode::Kill);
            self.proc_close_retry.clear();
            None
        } else if !proc.ping() {
            self.begin_proc_reconnect(now);
            None
        } else {
            self.proc_close_retry.defer(now);
            Some(iid)
        }
    }

    /// Subscribes live process-using instance journals and cancels stale
    /// subscriptions for finished or failed instances.
    pub(super) fn sync_proc_subscriptions(&mut self, now: Instant) {
        if self.proc.is_none() {
            return;
        }
        let live: BTreeSet<String> = self
            .apps
            .host()
            .process_instance_iids()
            .into_iter()
            .collect();
        self.cancel_stale_subscriptions(&live);
        if self.subscription_retry.blocked(now) {
            return;
        }
        let mut all_ok = true;
        for key in live {
            if self.proc_subscribed.contains(&key) {
                continue;
            }
            let Some(journal) = journal_from_iid(&key) else {
                continue;
            };
            let Some(proc) = self.proc.as_mut() else {
                return;
            };
            let from_off = proc
                .next_subscribe_offset(&key)
                .or_else(|| {
                    self.proc_snapshots
                        .get(&key)
                        .map(lattice_proc_host::RecoverySnapshot::end_off)
                })
                .unwrap_or(0);
            if proc
                .subscribe_live(key.clone(), journal, Offset::new(from_off))
                .is_ok()
            {
                self.proc_subscribed.insert(key);
            } else {
                self.subscription_retry.defer(now);
                all_ok = false;
                break;
            }
        }
        if all_ok {
            self.subscription_retry.clear();
        }
    }

    fn cancel_stale_subscriptions(&mut self, live: &BTreeSet<String>) {
        let stale: Vec<String> = self
            .proc_subscribed
            .iter()
            .filter(|key| !live.contains(*key))
            .cloned()
            .collect();
        for key in stale {
            if let Some(proc) = self.proc.as_mut() {
                proc.cancel_subscription(&key);
            }
            self.proc_subscribed.remove(&key);
        }
    }

    /// Prunes every placement of removed instances; failed durable commits
    /// are requeued with backoff (WSPC-43, WSPC-44).
    pub(super) fn drain_placement_prunes(&mut self, now: Instant) {
        if self.prune_retry.blocked(now) {
            return;
        }
        let pending = self.apps.host_mut().take_pending_placement_prunes();
        if pending.is_empty() {
            self.prune_retry.clear();
            return;
        }
        let mut failed = Vec::new();
        for iid in pending {
            match self.workspace.remove_placements(self.apps.host_mut(), &iid) {
                PruneOutcome::Failed => failed.push(iid),
                PruneOutcome::Removed | PruneOutcome::Absent => {}
            }
        }
        if failed.is_empty() {
            self.prune_retry.clear();
        } else {
            for iid in failed {
                self.apps.host_mut().requeue_placement_prune(iid);
            }
            self.prune_retry.defer(now);
        }
    }

    fn finish_closed(&mut self, iid: &str, ok: bool, now: Instant) {
        let valid = InstanceId::new(iid);
        self.proc_closing.remove(iid);
        if let Some(proc) = self.proc.as_mut() {
            proc.cancel_subscription(iid);
        }
        self.proc_subscribed.remove(iid);
        if !ok {
            if self.proc.as_mut().is_some_and(ProcService::ping) {
                if let Some(valid) = &valid {
                    self.apps.host_mut().requeue_proc_close(valid);
                }
                self.proc_close_retry.defer(now);
                return;
            }
            if let Some(valid) = &valid {
                self.apps.host_mut().requeue_proc_close(valid);
            }
            self.begin_proc_reconnect(now);
            return;
        }
        self.proc_close_retry.clear();
        if let Some(valid) = valid {
            let _finished = self.apps.host_mut().finish_close(&valid);
        }
    }

    fn begin_proc_reconnect(&mut self, now: Instant) {
        if self.proc_socket.is_none() {
            self.fail_proc_daemon();
            return;
        }
        if !self.proc_reconnect.begin(now) {
            return;
        }
        self.proc = None;
        self.proc_subscribed.clear();
        self.proc_close_retry.clear();
        self.subscription_retry.clear();
        self.requeue_active_proc_closes();
        self.apps.clear_process_events();
        self.apps.host_mut().suspend_process_runners();
    }

    fn requeue_active_proc_closes(&mut self) {
        let active: Vec<String> = self.proc_closing.keys().cloned().collect();
        self.proc_closing.clear();
        for key in active {
            if let Some(valid) = InstanceId::new(&key) {
                self.apps.host_mut().requeue_proc_close(&valid);
            }
        }
    }

    fn fail_proc_daemon(&mut self) {
        self.proc = None;
        self.apps.host_mut().set_process_recoveries(BTreeMap::new());
        self.apps.host_mut().mark_process_daemon_lost();
        self.proc_subscribed.clear();
        self.proc_close_retry.clear();
        self.subscription_retry.clear();
        self.prune_retry.clear();
        self.finish_closes_locally();
    }

    fn finish_closes_locally(&mut self) {
        let active: Vec<String> = self.proc_closing.keys().cloned().collect();
        self.proc_closing.clear();
        for key in active {
            if let Some(valid) = InstanceId::new(&key) {
                let _finished = self.apps.host_mut().finish_close(&valid);
            }
        }
        let pending = self.apps.host_mut().take_pending_proc_closes();
        for (iid, _mode) in pending {
            let _finished = self.apps.host_mut().finish_close(&iid);
        }
    }
}
