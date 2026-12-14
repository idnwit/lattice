//! Pane-mode restart restoration (IDR-4, IDR-5, IDR-14 to IDR-17): resolves
//! each stored creation fact against the loaded project set and package
//! cache, and starts it with its unchanged `iid` and a fresh state-stream
//! incarnation.

use std::time::Instant;

use lattice_app_host::{CreationFact, DesiredPackage, PaneRestore};
use lattice_app_package::PackageId;
use lattice_package_cache::PackageStore;

use super::{WorkerRuntime, fresh_incarnation};

impl<S: PackageStore> WorkerRuntime<S> {
    /// Resolves every pending stored pane-mode instance: starts it when its
    /// package and project are available, marks it `failed` when either is
    /// unavailable (IDR-4, IDR-5), or keeps it pending while package
    /// availability is still unknown (IDR-15).
    ///
    /// Returns how many facts were resolved by this pump.
    pub(super) fn restore_panes(&mut self, now: Instant) -> usize {
        if self.pending_panes.is_empty() {
            self.restore_retry.clear();
            return 0;
        }
        if !self.projects_ready {
            return 0;
        }
        if self.restore_retry.blocked(now) {
            return 0;
        }
        let facts = std::mem::take(&mut self.pending_panes);
        let mut pending = Vec::new();
        let mut resolved: usize = 0;
        let mut iter = facts.into_iter();
        let mut retry = false;
        while let Some(fact) = iter.next() {
            match self.classify_restore(fact) {
                RestoreStep::Pending(fact) => pending.push(fact),
                RestoreStep::Failed(fact) => {
                    if let RestoreAttempt::Retry(fact) = self.restore_failed_fact(fact) {
                        pending.push(fact);
                        retry = true;
                    } else {
                        resolved = resolved.saturating_add(1);
                    }
                }
                RestoreStep::Start(fact, package) => match self.restore_started(fact, *package) {
                    RestoreAttempt::Resolved => resolved = resolved.saturating_add(1),
                    RestoreAttempt::Retry(fact) => {
                        pending.push(fact);
                        retry = true;
                    }
                    RestoreAttempt::Entropy(fact) => {
                        pending.push(fact);
                        pending.extend(iter.by_ref());
                        retry = true;
                        break;
                    }
                },
            }
        }
        self.pending_panes = pending;
        self.sync_pending_facts_to_host();
        if retry {
            self.restore_retry.defer(now);
        } else {
            self.restore_retry.clear();
        }
        resolved
    }

    /// Retries pending closes while the close retry deadline passed;
    /// last-placement closes cancel when a placement returns (IM-12,
    /// IDR-23), while explicit finish closes always retry (IR-17).
    pub(super) fn retry_pending_closes(&mut self, now: Instant) -> usize {
        if self.close_retry.blocked(now) {
            return usize::from(self.has_pending_closes());
        }
        let remaining = {
            let workspace = &self.workspace;
            self.apps
                .host_mut()
                .retry_pending_closes(|iid| workspace.attaches(iid))
        };
        if remaining > 0 {
            self.close_retry.defer(now);
        } else {
            self.close_retry.clear();
        }
        remaining
    }

    pub(super) fn has_pending_closes(&self) -> bool {
        self.apps.host().has_pending_closes()
    }

    /// Records the pending facts on the host so later store writes preserve
    /// them even without a directory record (IDR-15, IDR-17).
    pub(super) fn sync_pending_facts_to_host(&mut self) {
        let facts = self.pending_panes.clone();
        self.apps.host_mut().set_pending_creation_facts(&facts);
    }

    /// Resolves one stored fact against the project set, cache, and
    /// provisioning state (IDR-14, IDR-15).
    fn classify_restore(&mut self, fact: CreationFact) -> RestoreStep {
        if !self.projects.contains(fact.project()) {
            return RestoreStep::Failed(fact);
        }
        let Ok(id) = PackageId::parse(fact.package_id()) else {
            return RestoreStep::Failed(fact);
        };
        match self.packages.core_mut().read(&id) {
            Ok(Some(bytes)) => match self.wiring.wire_cached(id, &bytes) {
                Some(package) => RestoreStep::Start(fact, Box::new(package)),
                None => RestoreStep::Failed(fact),
            },
            Err(_) => RestoreStep::Failed(fact),
            Ok(None) if self.package_pending(id) => RestoreStep::Pending(fact),
            Ok(None) => RestoreStep::Failed(fact),
        }
    }

    /// Whether a missing cached package outcome is still unknown: no
    /// inventory has arrived, or the inventory desires it and its fetch is
    /// queued or in flight (IDR-15).
    fn package_pending(&self, id: PackageId) -> bool {
        let core = self.packages.core();
        if core.source().is_none() {
            return true;
        }
        core.desired().contains(&id) && core.fetch_pending(&id)
    }

    /// Starts one restored pane-mode instance (IDR-4, IDR-6, IDR-7).
    fn restore_started(&mut self, fact: CreationFact, package: DesiredPackage) -> RestoreAttempt {
        let retry = fact.clone();
        let Ok(incarnation) = fresh_incarnation(&mut self.entropy) else {
            return RestoreAttempt::Entropy(retry);
        };
        let iid = fact.iid().clone();
        let restore = PaneRestore::Start {
            package: Box::new(package),
            incarnation,
        };
        let outcome = self
            .apps
            .host_mut()
            .restore_pane_instance(fact, &self.projects, restore);
        match outcome {
            Ok(()) => RestoreAttempt::Resolved,
            // A failed initialization after the record committed keeps its
            // failed slot and record (IDR-17).
            Err(_) if self.apps.host().instance_status(iid.as_str()).is_some() => {
                RestoreAttempt::Resolved
            }
            // No slot exists: the fact stays stored and pending (IDR-17).
            Err(_) => RestoreAttempt::Retry(retry),
        }
    }

    /// Records one unavailable-package or unavailable-project instance as
    /// `failed` (IDR-5); a pre-slot failure keeps the fact pending (IDR-17).
    fn restore_failed_fact(&mut self, fact: CreationFact) -> RestoreAttempt {
        let retry = fact.clone();
        let iid = fact.iid().clone();
        let outcome =
            self.apps
                .host_mut()
                .restore_pane_instance(fact, &self.projects, PaneRestore::Failed);
        match outcome {
            Ok(()) => RestoreAttempt::Resolved,
            Err(_) if self.apps.host().instance_status(iid.as_str()).is_some() => {
                RestoreAttempt::Resolved
            }
            Err(_) => RestoreAttempt::Retry(retry),
        }
    }
}

/// One stored fact's next restoration step.
enum RestoreStep {
    /// Start on an available, matching package.
    Start(CreationFact, Box<DesiredPackage>),
    /// Package or project is unavailable; enter phase `failed`.
    Failed(CreationFact),
    /// Package availability is still unknown; retry later.
    Pending(CreationFact),
}

/// Outcome of one restoration attempt.
enum RestoreAttempt {
    /// The fact is resolved into a slot or failed record.
    Resolved,
    /// No slot or record was created; the fact stays pending and retried.
    Retry(CreationFact),
    /// The random source failed; the fact and the rest stay pending.
    Entropy(CreationFact),
}

#[cfg(test)]
mod tests;
