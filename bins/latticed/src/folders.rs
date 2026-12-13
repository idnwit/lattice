//! The worker's project folder probe: the blocking checks of rows 4 and 5
//! of PJR-9 on the blocking pool, bounded by `PRJ_FOLDER_CHECK_TIMEOUT`
//! (PJR-13), so a hung filesystem never stalls the owner loop (LD-9).

use lattice_app_runtime::{FolderCheck, FolderProbe, canonical_dir};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

/// `PRJ_FOLDER_CHECK_TIMEOUT` of PJR-13: a local folder answers in
/// microseconds, so 2 s only fails a hung network or FUSE mount.
pub(crate) const PRJ_FOLDER_CHECK_TIMEOUT: Duration = Duration::from_secs(2);

/// The production probe: [`canonical_dir`] bounded by
/// [`PRJ_FOLDER_CHECK_TIMEOUT`].
pub(crate) fn probe() -> FolderProbe {
    bounded(canonical_dir, PRJ_FOLDER_CHECK_TIMEOUT)
}

/// `check` on the blocking pool, answering `None` past `limit`. A check
/// past its limit keeps its blocking thread until the filesystem returns.
fn bounded(check: fn(&Path) -> Option<String>, limit: Duration) -> FolderProbe {
    Arc::new(move |folder: PathBuf| {
        Box::pin(async move {
            let blocking = tokio::task::spawn_blocking(move || check(&folder));
            match tokio::time::timeout(limit, blocking).await {
                Ok(Ok(canonical)) => canonical,
                Ok(Err(_)) | Err(_) => None,
            }
        }) as FolderCheck
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hung(_folder: &Path) -> Option<String> {
        std::thread::sleep(Duration::from_millis(500));
        Some("/late".to_owned())
    }

    fn quick(_folder: &Path) -> Option<String> {
        Some("/fast".to_owned())
    }

    #[test]
    fn a_check_past_its_limit_answers_none() {
        let executor = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .expect("executor");
        let slow = bounded(hung, Duration::from_millis(20));
        let fast = bounded(quick, Duration::from_millis(200));
        let started = std::time::Instant::now();
        assert_eq!(
            executor.block_on(slow(PathBuf::from("/x"))),
            None,
            "case=timeout"
        );
        assert!(
            started.elapsed() < Duration::from_millis(400),
            "case=bounded wait"
        );
        assert_eq!(
            executor.block_on(fast(PathBuf::from("/x"))),
            Some("/fast".to_owned()),
            "case=answer"
        );
    }
}
