use crate::error::{PairingError, Result};
use lattice_identity::NodeKey;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;
use zeroize::Zeroizing;

/// Filename of the owner-only private identity key.
pub const IDENTITY_KEY_FILE: &str = "identity.key";

/// Loads the node identity, creating it with owner-only permissions on first use.
///
/// The file contains exactly 32 raw ed25519 seed bytes. Existing files are
/// stable and are never regenerated. Any length other than 32 bytes is
/// `identity.corrupt`.
///
/// First-use creation never exposes an empty or partial `identity.key`: the
/// seed is written to an owner-only temporary file in the same directory,
/// fsynced, and published by an atomic hard link that fails when a winner
/// already exists. Concurrent creators therefore either win the link or read
/// the winner's bytes, and crash recovery never sees a truncated final file.
/// Temporary files are removed on every outcome.
///
/// # Errors
/// Returns `identity.io` for filesystem or OS randomness failures and
/// `identity.corrupt` for malformed existing content.
pub fn load_or_create_identity(data_dir: &Path) -> Result<NodeKey> {
    fs::create_dir_all(data_dir)
        .map_err(|source| PairingError::identity_io(data_dir.to_path_buf(), source))?;
    let path = data_dir.join(IDENTITY_KEY_FILE);
    match read_identity(&path) {
        Ok(key) => return Ok(key),
        Err(PairingError::IdentityIo { ref source, .. })
            if source.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }

    let seed = os_random_seed(data_dir)?;
    create_identity(data_dir, &path, &seed)
}

fn create_identity(data_dir: &Path, path: &Path, seed: &[u8; 32]) -> Result<NodeKey> {
    // The temporary file is unique per attempt: the random suffix comes from
    // the same OS randomness as the seed, so concurrent creators never collide
    // on it, and `create_new` closes even that race.
    let mut suffix = [0_u8; 8];
    getrandom::fill(&mut suffix)
        .map_err(|error| PairingError::identity_io(data_dir.to_path_buf(), io_other(error)))?;
    let mut hex = String::with_capacity(16);
    for byte in suffix {
        hex.push_str(&format!("{byte:02x}"));
    }
    let temp = data_dir.join(format!(".identity.key.{hex}.tmp"));
    let outcome = write_temp_and_link(&temp, path, seed);
    // The temporary file is cleaned up on every outcome: it is never a valid
    // identity file and must never survive into a later creation attempt.
    let _ignored = fs::remove_file(&temp);
    match outcome {
        Ok(()) => {
            if let Ok(dir) = fs::File::open(data_dir) {
                let _ignored = dir.sync_all();
            }
            Ok(NodeKey::from_seed(*seed))
        }
        Err(source) if source.kind() == std::io::ErrorKind::AlreadyExists => {
            // A concurrent creator won the atomic link: its complete, fsynced
            // bytes are the identity, never our unlinked seed.
            read_identity(path)
        }
        Err(source) => Err(PairingError::identity_io(path.to_path_buf(), source)),
    }
}

fn write_temp_and_link(temp: &Path, path: &Path, seed: &[u8; 32]) -> std::io::Result<()> {
    let mut create = OpenOptions::new();
    create.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        create.mode(0o600);
    }
    let written = create
        .open(temp)
        .and_then(|mut file| file.write_all(seed).and_then(|()| file.sync_all()));
    written?;
    // Hard-link-if-absent is atomic on Linux and macOS: either the link wins
    // and the final name appears with complete fsynced content in one step,
    // or it fails with `AlreadyExists` and no byte of ours is ever visible.
    fs::hard_link(temp, path)
}

fn read_identity(path: &Path) -> Result<NodeKey> {
    reject_loose_permissions(path)?;
    let bytes = Zeroizing::new(
        fs::read(path).map_err(|source| PairingError::identity_io(path.to_path_buf(), source))?,
    );
    let seed: [u8; 32] = bytes
        .as_slice()
        .try_into()
        .map_err(|_| PairingError::IdentityCorrupt)?;
    Ok(NodeKey::from_seed(seed))
}

/// An existing Unix identity file readable by anyone but the owner is an
/// `identity.io` failure (PAIR-24); the key is never used, never regenerated.
#[cfg(unix)]
fn reject_loose_permissions(path: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt as _;
    let metadata = fs::metadata(path)
        .map_err(|source| PairingError::identity_io(path.to_path_buf(), source))?;
    if metadata.permissions().mode() & 0o077 != 0 {
        return Err(PairingError::identity_io(
            path.to_path_buf(),
            std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "identity key file permissions are not owner-only",
            ),
        ));
    }
    Ok(())
}

#[cfg(not(unix))]
fn reject_loose_permissions(_: &Path) -> Result<()> {
    Ok(())
}

fn io_other(error: getrandom::Error) -> std::io::Error {
    std::io::Error::other(error)
}

fn os_random_seed(data_dir: &Path) -> Result<Zeroizing<[u8; 32]>> {
    let mut seed = Zeroizing::new([0_u8; 32]);
    getrandom::fill(seed.as_mut_slice())
        .map_err(|error| PairingError::identity_io(data_dir.to_path_buf(), io_other(error)))?;
    Ok(seed)
}
