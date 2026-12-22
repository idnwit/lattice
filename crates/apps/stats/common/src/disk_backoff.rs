/// Mounts whose last disk reading timed out, and when to read them again
/// (MX-53).
///
/// The host cannot cancel a `statvfs` that already blocks, so each retry of a
/// stalled filesystem can hold one more host thread. Doubling the wait without
/// a cap keeps them few for any outage, and recovery is noticed after at most
/// about the length of the outage. This is runner memory only and never enters the history.
#[derive(Debug, Default)]
pub struct DiskBackoff {
    stalled: Vec<Stall>,
}

#[derive(Debug)]
struct Stall {
    mount: String,
    next_wait: u32,
    samples_left: u32,
}

impl DiskBackoff {
    /// Starts one sample over `mounts` and forgets mounts that are gone.
    pub fn begin_sample(&mut self, mounts: &[String]) {
        self.stalled.retain(|stall| mounts.contains(&stall.mount));
        for stall in &mut self.stalled {
            stall.samples_left = stall.samples_left.saturating_sub(1);
        }
    }

    /// Whether this sample may read `mount`.
    #[must_use]
    pub fn is_due(&self, mount: &str) -> bool {
        !self
            .stalled
            .iter()
            .any(|stall| stall.mount == mount && stall.samples_left > 0)
    }

    /// Records that reading `mount` hit its deadline.
    pub fn timed_out(&mut self, mount: &str) {
        let known = self.stalled.iter_mut().find(|stall| stall.mount == mount);
        let Some(stall) = known else {
            self.stalled.push(Stall {
                mount: mount.to_owned(),
                next_wait: 2,
                samples_left: 2,
            });
            return;
        };
        // One more than the skipped samples: `begin_sample` counts first.
        stall.samples_left = stall.next_wait.saturating_add(1);
        stall.next_wait = stall.next_wait.saturating_mul(2);
    }

    /// Records that reading `mount` returned in time, with or without a value.
    pub fn completed(&mut self, mount: &str) {
        self.stalled.retain(|stall| stall.mount != mount);
    }
}

#[cfg(test)]
mod tests {
    use lattice_metrics::MX_HISTORY_TICKS;

    use super::*;

    /// Sample numbers of `0..samples` in which a mount that always stalls is read.
    fn attempts(samples: u32) -> Vec<u32> {
        let mounts = ["/stalled".to_owned()];
        let mut backoff = DiskBackoff::default();
        let mut read = Vec::new();
        for sample in 0..samples {
            backoff.begin_sample(&mounts);
            assert!(backoff.is_due("/healthy"), "case=other-mounts-unaffected");
            if backoff.is_due("/stalled") {
                read.push(sample);
                backoff.timed_out("/stalled");
            }
        }
        read
    }

    #[test]
    fn stalled_mount_waits_twice_as_long_after_each_timeout_mx_53() {
        assert_eq!(attempts(32), vec![0, 2, 5, 10, 19]);
    }

    #[test]
    fn stalled_mount_retries_stay_few_over_a_month_mx_53() {
        let month = 30 * 24 * MX_HISTORY_TICKS;
        assert!(attempts(month).len() <= 20, "case=bounded-attempts");
        assert!(
            attempts(month).last().is_some_and(|last| *last > month / 3),
            "case=still-retried"
        );
    }

    #[test]
    fn completed_or_removed_mount_is_read_every_sample_mx_53() {
        let mounts = ["/a".to_owned()];
        let mut backoff = DiskBackoff::default();
        backoff.timed_out("/a");
        backoff.begin_sample(&mounts);
        assert!(!backoff.is_due("/a"), "case=waiting");
        backoff.begin_sample(&mounts);
        assert!(backoff.is_due("/a"), "case=due");
        backoff.completed("/a");
        backoff.begin_sample(&mounts);
        assert!(backoff.is_due("/a"), "case=recovered");
        backoff.timed_out("/a");
        backoff.begin_sample(&[]);
        assert!(backoff.is_due("/a"), "case=remounted");
    }
}
