//! The PAIR-18 atomic write discipline every durable store of the data
//! dir follows: a temporary file in the same directory, fully written and
//! synced, then renamed over the target. A failure leaves the old file
//! untouched and removes the temporary one where possible.

use std::io::{self, Write};
use std::path::Path;

/// Atomically writes `bytes` as `directory/file_name`.
pub(crate) fn write_atomic(directory: &Path, file_name: &str, bytes: &[u8]) -> io::Result<()> {
    std::fs::create_dir_all(directory)?;
    let target = directory.join(file_name);
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos());
    let mut collision_error = None;
    for unique in 0_u8..=100 {
        let temp = directory.join(format!(
            ".{file_name}.tmp.{}.{stamp}.{unique}",
            std::process::id()
        ));
        let outcome = write_temp_then_rename(&temp, &target, directory, bytes);
        match outcome {
            Ok(()) => return Ok(()),
            Err(source) if source.kind() == io::ErrorKind::AlreadyExists => {
                collision_error = Some(source);
            }
            Err(source) => {
                let _ignored = std::fs::remove_file(&temp);
                return Err(source);
            }
        }
    }
    Err(collision_error.unwrap_or_else(|| io::Error::other("too many temporary-file collisions")))
}

fn write_temp_then_rename(
    temp: &Path,
    target: &Path,
    directory: &Path,
    bytes: &[u8],
) -> io::Result<()> {
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(temp)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(temp, target)?;
    if let Ok(dir) = std::fs::File::open(directory) {
        let _ignored = dir.sync_all();
    }
    Ok(())
}
