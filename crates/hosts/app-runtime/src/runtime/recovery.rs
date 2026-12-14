//! Pane-mode restart restoration (IDR-4, IDR-5): resolves each stored
//! creation fact against the loaded project set and package cache, and
//! starts it with its unchanged `iid` and a fresh state-stream incarnation.

use std::time::Instant;

use lattice_app_host::{CreationFact, DesiredPackage, PaneRestore};
use lattice_app_package::PackageId;
use lattice_package_cache::PackageStore;

use super::{MAX_RETRY_BACKOFF, WorkerRuntime, fresh_incarnation};

impl<S: PackageStore> WorkerRuntime<S> {
    /// Resolves every pending stored pane-mode instance: starts it when its
    /// package and project are available, marks it `failed` when either is
    /// unavailable (IDR-4, IDR-5), or keeps it pending while no package
    /// inventory has arrived and the cache is still empty.
    ///
    /// Returns how many facts were resolved by this pump.
    pub(super) fn restore_panes(&mut self, now: Instant) -> usize {
        if self.pending_panes.is_empty() || !self.projects_ready {
            return 0;
        }
        if self.retry_at.is_some_and(|at| now < at) {
            return 0;
        }
        let facts = std::mem::take(&mut self.pending_panes);
        let mut pending = Vec::new();
        let mut resolved: usize = 0;
        let mut iter = facts.into_iter();
        let mut entropy_failed = false;
        while let Some(fact) = iter.next() {
            match self.classify_restore(fact) {
                RestoreStep::Pending(fact) => pending.push(fact),
                RestoreStep::Failed(fact) => {
                    self.mark_restore_failed(fact);
                    resolved = resolved.saturating_add(1);
                }
                RestoreStep::Start(fact, package) => {
                    if self.restore_started(fact, *package, &mut pending, &mut iter) {
                        entropy_failed = true;
                        break;
                    }
                    resolved = resolved.saturating_add(1);
                }
            }
        }
        self.pending_panes = pending;
        if entropy_failed {
            self.retry_at = Some(now + self.backoff);
            self.backoff = self.backoff.saturating_mul(2).min(MAX_RETRY_BACKOFF);
        }
        resolved
    }

    /// Resolves one stored fact against the project set and package cache.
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
            Ok(None) | Err(_) if self.may_still_arrive(id) => RestoreStep::Pending(fact),
            Ok(None) | Err(_) => RestoreStep::Failed(fact),
        }
    }

    /// Whether a missing cached package may still arrive: a received
    /// inventory still desires it, or no inventory exists and the cache is
    /// still empty.
    fn may_still_arrive(&self, id: PackageId) -> bool {
        let core = self.packages.core();
        if core.source().is_some() {
            core.desired().contains(&id)
        } else {
            core.cache().is_empty()
        }
    }

    /// Starts one restored pane-mode instance; `true` when the random
    /// source failed and the fact plus the remaining facts stay pending.
    fn restore_started(
        &mut self,
        fact: CreationFact,
        package: DesiredPackage,
        pending: &mut Vec<CreationFact>,
        iter: &mut std::vec::IntoIter<CreationFact>,
    ) -> bool {
        let Ok(incarnation) = fresh_incarnation(&mut self.entropy) else {
            pending.push(fact);
            pending.extend(iter.by_ref());
            return true;
        };
        let restore = PaneRestore::Start {
            package: Box::new(package),
            incarnation,
        };
        // The host records a failed start on the slot itself; a guest
        // init failure leaves the instance in phase `failed` (IDR-5).
        drop(
            self.apps
                .host_mut()
                .restore_pane_instance(fact, &self.projects, restore),
        );
        false
    }

    fn mark_restore_failed(&mut self, fact: CreationFact) {
        // The host keeps the failed slot and its directory record (IDR-5).
        drop(
            self.apps
                .host_mut()
                .restore_pane_instance(fact, &self.projects, PaneRestore::Failed),
        );
    }
}

/// One stored fact's next restoration step.
enum RestoreStep {
    /// Start on an available, matching package.
    Start(CreationFact, Box<DesiredPackage>),
    /// Package or project is unavailable; enter phase `failed`.
    Failed(CreationFact),
    /// No inventory has arrived and the cache is empty; retry later.
    Pending(CreationFact),
}
