//! The worker's project folder probe: the blocking checks of rows 4 and 5
//! of PJR-9 on the blocking pool, bounded by `PRJ_FOLDER_CHECK_TIMEOUT`
//! (PJR-13), so a hung filesystem never stalls the owner loop (LD-9).

use lattice_app_runtime::{FolderCheck, FolderProbe, ProjectRoots, canonical_dir};
use lattice_pairing::Config;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

/// `PRJ_FOLDER_CHECK_TIMEOUT` of PJR-13: a local folder answers in
/// microseconds, so 2 s only fails a hung network or FUSE mount.
pub(crate) const PRJ_FOLDER_CHECK_TIMEOUT: Duration = Duration::from_secs(2);

/// The startup root resolution of `docs/specs/app_sdk/04-fs-roots.md` and
/// step 3 of LD-23: the worker roots are exactly the canonical home and
/// the canonical configured `[worker] project_roots` entries (FSR-1), a
/// configured entry that does not resolve to an existing directory stops
/// the worker as `latticed.roots` (FSR-3), and an entry equal to the home
/// or another entry adds no further root (PAIR-46). The denied-object
/// sources of FS-28 — the Lattice data dir and `~/.ssh` — are retained even
/// when absent so each filesystem call rechecks their resolved object (FS-29).
pub(crate) fn resolve_roots(
    config: &Config,
    data_dir: &Path,
) -> Result<ProjectRoots, crate::error::DaemonError> {
    let failure = || crate::error::DaemonError::roots();
    let home = std::env::home_dir().ok_or_else(failure)?;
    let home = canonical_existing_dir(&home).ok_or_else(failure)?;
    let mut roots = BTreeSet::from([home.clone()]);
    for entry in config.project_roots() {
        let resolved = canonical_existing_dir(Path::new(entry)).ok_or_else(failure)?;
        roots.insert(resolved);
    }
    Ok(ProjectRoots::new(
        roots.into_iter().collect(),
        denied_sources(&home, data_dir),
    ))
}

/// Candidate denied-object paths of FS-28, kept as sources even when absent
/// so the filesystem port rechecks canonicalization per call.
pub(crate) fn denied_sources(home: &Path, data_dir: &Path) -> Vec<PathBuf> {
    let mut denied = Vec::new();
    for path in [data_dir.to_path_buf(), home.join(".ssh")] {
        if !denied.contains(&path) {
            denied.push(path.clone());
        }
        if let Ok(canonical) = path.canonicalize()
            && !denied.contains(&canonical)
        {
            denied.push(canonical);
        }
    }
    denied
}

/// The canonical form of `path` when it names an existing directory.
fn canonical_existing_dir(path: &Path) -> Option<PathBuf> {
    let canonical = path.canonicalize().ok()?;
    canonical.is_dir().then_some(canonical)
}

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

    fn config_with_roots(roots: &[&str]) -> lattice_pairing::Config {
        let chain =
            lattice_link_contract::Chain::direct("192.0.2.1:9000".parse().expect("socket addr"))
                .to_text();
        let list = roots
            .iter()
            .map(|root| format!("\"{root}\""))
            .collect::<Vec<_>>()
            .join(", ");
        let text = format!(
            "[node]\nrole = \"worker\"\nchains = [\"{chain}\"]\n\n[worker]\nproject_roots = [{list}]\n"
        );
        lattice_pairing::Config::parse(&text).expect("config")
    }

    // FSR-1, FSR-3: configured entries resolve canonicalized beside the
    /// home; a missing or non-directory entry is `latticed.roots`.
    #[test]
    fn resolve_roots_accepts_existing_directories_and_refuses_the_rest() {
        let dir = tempfile::tempdir().expect("data dir");
        let root = tempfile::tempdir().expect("root dir");
        let canonical = root.path().canonicalize().expect("canonical");
        let ok = config_with_roots(&[&canonical.display().to_string()]);
        assert!(
            resolve_roots(&ok, dir.path()).is_ok(),
            "case=existing directory"
        );

        let missing = root.path().join("missing").display().to_string();
        let bad = config_with_roots(&[&missing]);
        let error = resolve_roots(&bad, dir.path()).expect_err("missing");
        assert_eq!(error.code(), "latticed.roots", "case=missing entry");

        let file = root.path().join("file");
        std::fs::write(&file, b"x").expect("file");
        let file_config = config_with_roots(&[&file.display().to_string()]);
        let error = resolve_roots(&file_config, dir.path()).expect_err("file");
        assert_eq!(error.code(), "latticed.roots", "case=file entry");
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
    #[cfg(unix)]
    #[test]
    fn denied_sources_include_absent_candidates_and_resolve_later() {
        let home = tempfile::tempdir().expect("home");
        let home = canonical_existing_dir(home.path()).expect("canonical home");
        let data = tempfile::tempdir().expect("data");
        let data = canonical_existing_dir(data.path()).expect("canonical data");
        let ssh = home.join(".ssh");
        assert!(!ssh.exists());
        let sources = denied_sources(&home, &data);
        assert!(sources.contains(&ssh), "case=absent-ssh-candidate");
        assert!(sources.contains(&data), "case=data-dir");
        let real = home.join("real-ssh");
        std::fs::create_dir(&real).expect("real dir");
        std::os::unix::fs::symlink("real-ssh", &ssh).expect("ssh symlink");
        let sources = denied_sources(&home, &data);
        assert!(
            sources.contains(&real.canonicalize().expect("canonical real")),
            "case=resolved-later-target"
        );
    }
}
