//! Package jobs of one worker connection, fetches or viewer compiles: one
//! in flight, each package once, failures final, and the tracked set
//! bounded (PP-66, PP-67, PP-69, PP-77).

use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll, Waker};

use lattice_app_package::PackageId;
use tokio::sync::oneshot;

use crate::viewers::DECK_MAX_CACHED_PACKAGES;

/// The single job in flight.
struct InFlight<T> {
    id: PackageId,
    app: String,
    reply: oneshot::Receiver<Option<T>>,
    /// The reply once received; a dropped task counts as a failure.
    done: Option<Option<T>>,
}

impl<T> InFlight<T> {
    fn poll_done(&mut self, cx: &mut Context<'_>) -> Poll<()> {
        if self.done.is_none() {
            let Poll::Ready(reply) = Pin::new(&mut self.reply).poll(cx) else {
                return Poll::Pending;
            };
            self.done = Some(reply.ok().flatten());
        }
        Poll::Ready(())
    }
}

/// One finished job: the package, the record app that asked, and the
/// result, `None` for a failure.
pub(crate) struct Finished<T> {
    pub(crate) id: PackageId,
    pub(crate) app: String,
    pub(crate) result: Option<T>,
}

/// Packages waiting, in flight, or failed on one connection.
///
/// At most `DECK_MAX_CACHED_PACKAGES` packages are tracked at once
/// (PP-77), so the failed set is bounded too.
pub(crate) struct Jobs<T> {
    /// Waiting packages with the application id of the record that asked.
    waiting: BTreeMap<PackageId, String>,
    in_flight: Option<InFlight<T>>,
    failed: BTreeSet<PackageId>,
}

impl<T> Default for Jobs<T> {
    fn default() -> Self {
        Self {
            waiting: BTreeMap::new(),
            in_flight: None,
            failed: BTreeSet::new(),
        }
    }
}

impl<T> Jobs<T> {
    /// Whether a job of `id` failed on this connection (PP-69).
    pub(crate) fn failed(&self, id: &PackageId) -> bool {
        self.failed.contains(id)
    }

    /// Asks for `id` on behalf of a record of `app`.
    ///
    /// Returns whether the job is waiting or in flight; `false` when it
    /// failed before or the tracked set is full (PP-77).
    pub(crate) fn request(&mut self, id: PackageId, app: &str) -> bool {
        let in_flight = self.in_flight.as_ref().is_some_and(|job| job.id == id);
        if in_flight || self.waiting.contains_key(&id) {
            return true;
        }
        if self.failed.contains(&id) || self.tracked() >= DECK_MAX_CACHED_PACKAGES {
            return false;
        }
        self.waiting.insert(id, app.to_owned());
        true
    }

    /// The next job to start, only while none is in flight (PP-66).
    pub(crate) fn next(&mut self) -> Option<(PackageId, String)> {
        if self.in_flight.is_some() {
            return None;
        }
        self.waiting.pop_first()
    }

    /// Marks the job of `id` as in flight.
    pub(crate) fn start(
        &mut self,
        id: PackageId,
        app: String,
        reply: oneshot::Receiver<Option<T>>,
    ) {
        self.in_flight = Some(InFlight {
            id,
            app,
            reply,
            done: None,
        });
    }

    /// Takes the finished job; a failure is recorded as final (PP-69).
    pub(crate) fn take_finished(&mut self) -> Option<Finished<T>> {
        let in_flight = self.in_flight.as_mut()?;
        if in_flight.poll_done(&mut Context::from_waker(Waker::noop())) == Poll::Pending {
            return None;
        }
        let done = self.in_flight.take()?;
        let result = done.done.flatten();
        if result.is_none() {
            self.failed.insert(done.id);
        }
        Some(Finished {
            id: done.id,
            app: done.app,
            result,
        })
    }

    /// Records a finished job whose result the deck refused (PP-70, PP-72).
    pub(crate) fn fail(&mut self, id: PackageId) {
        self.failed.insert(id);
    }

    /// Ready when the job in flight has finished.
    pub(crate) fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<()> {
        match self.in_flight.as_mut() {
            Some(in_flight) => in_flight.poll_done(cx),
            None => Poll::Pending,
        }
    }

    fn tracked(&self) -> usize {
        self.waiting
            .len()
            .saturating_add(self.failed.len())
            .saturating_add(usize::from(self.in_flight.is_some()))
    }
}

#[cfg(test)]
mod tests {
    use lattice_app_package::PackageId;
    use tokio::sync::oneshot;

    use super::Jobs;
    use crate::viewers::DECK_MAX_CACHED_PACKAGES;

    const APP: &str = "dev.lattice.fixture";

    fn id(seed: &str) -> PackageId {
        PackageId::of_bytes(seed.as_bytes())
    }

    #[test]
    fn one_job_at_a_time_and_each_package_once_pp_66_pp_67() {
        let mut jobs = Jobs::<()>::default();
        assert!(jobs.request(id("a"), APP), "case=a");
        assert!(jobs.request(id("a"), APP), "case=a-again");
        assert!(jobs.request(id("b"), APP), "case=b");
        let (first, app) = jobs.next().expect("first");
        let (reply, done) = oneshot::channel();
        jobs.start(first, app, done);
        assert!(jobs.request(first, APP), "case=in-flight");
        assert_eq!(jobs.next(), None, "case=pp-66-one-in-flight");
        assert!(jobs.take_finished().is_none(), "case=still-in-flight");
        reply.send(None).expect("receiver alive");
        let finished = jobs.take_finished().expect("finished");
        assert!(finished.result.is_none(), "case=failed");
        assert!(jobs.failed(&first), "case=pp-69-final");
        assert!(!jobs.request(first, APP), "case=not-again");
        let (second, _) = jobs.next().expect("second");
        assert_ne!(second, first, "case=pp-67-once");
        assert_eq!(jobs.next(), None, "case=no-third");
    }

    #[test]
    fn a_dropped_task_is_a_failure_pp_69() {
        let mut jobs = Jobs::<()>::default();
        assert!(jobs.request(id("a"), APP), "case=request");
        let (next, app) = jobs.next().expect("next");
        let (reply, done) = oneshot::channel();
        jobs.start(next, app, done);
        drop(reply);
        assert!(
            jobs.take_finished().expect("finished").result.is_none(),
            "case=dropped"
        );
        assert!(!jobs.request(next, APP), "case=not-requested-again");
    }

    #[test]
    fn many_distinct_packages_stop_at_the_bound_pp_77() {
        let mut jobs = Jobs::<()>::default();
        for n in 0..DECK_MAX_CACHED_PACKAGES {
            assert!(jobs.request(id(&n.to_string()), APP), "case=tracked-{n}");
        }
        assert!(!jobs.request(id("one-more"), APP), "case=refused");
        let (first, _) = jobs.next().expect("first");
        jobs.fail(first);
        assert!(!jobs.request(id("still-more"), APP), "case=failed-count");
    }
}
