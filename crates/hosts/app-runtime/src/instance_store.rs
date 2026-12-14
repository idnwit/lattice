//! The durable instance creation-fact store of
//! `docs/specs/app_sdk/11-instance-recovery.md`: one bounded file in the
//! worker data dir holding every live pane-mode instance's creation facts,
//! atomically written before any `/instances` delta that changes them
//! (IDR-1, IDR-3, IDR-11, IDR-12).

use std::io::{self, Read};
use std::path::{Path, PathBuf};

use lattice_app_host::{CreationFact, CreationFactSink, FactStoreError, ProjectId};
use lattice_app_package::{InstanceMode, PackageId};
use lattice_workspace::{
    IDIR_MAX_APP_BYTES, IDIR_MAX_INSTANCES, IDIR_MAX_PACKAGE_BYTES, IDIR_MAX_PARAMS_BYTES,
    InstanceId,
};
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Filename of the instance creation-fact store in the worker data dir
/// (`IDIR_STORE_FILE` of IDR-3).
pub const IDIR_STORE_FILE: &str = "instances.toml";

/// Max bytes of the store file (`IDIR_STORE_MAX_BYTES` of IDR-3):
/// `IDIR_MAX_INSTANCES` records with every field at its bound, each byte
/// TOML-escaped at its widest (`\uXXXX`), plus keys and quotes.
pub const IDIR_STORE_MAX_BYTES: usize =
    IDIR_MAX_INSTANCES * (RECORD_SYNTAX_BYTES + TOML_ESCAPE_BYTES * RECORD_FIELD_BYTES);

/// Widest TOML escape of one byte.
const TOML_ESCAPE_BYTES: usize = 6;

/// Bytes of one record's field values at their bounds.
const RECORD_FIELD_BYTES: usize = ID_ENCODING_BYTES
    + IDIR_MAX_APP_BYTES
    + IDIR_MAX_PACKAGE_BYTES
    + MODE_BYTES
    + ID_ENCODING_BYTES
    + IDIR_MAX_PARAMS_BYTES;

/// Bytes of a directory id's wire encoding (ID-25).
const ID_ENCODING_BYTES: usize = 32;

/// Widest instance-mode spelling (`pane`, `project`, `worker`).
const MODE_BYTES: usize = 7;

/// Keys, quotes, and newlines of one record, rounded up.
const RECORD_SYNTAX_BYTES: usize = 128;

/// Failure to load the instance creation-fact store at start; the worker
/// stops (IDR-3, WST-6).
#[derive(Debug, Error)]
pub enum InstanceStoreError {
    /// The store file exists but cannot be read.
    #[error("instance store {path} unreadable: {source}")]
    Io {
        /// The store file.
        path: PathBuf,
        /// The read failure.
        source: io::Error,
    },
    /// The store file is larger than [`IDIR_STORE_MAX_BYTES`] (IDR-3).
    #[error("instance store exceeds {IDIR_STORE_MAX_BYTES} bytes")]
    TooLarge,
    /// The store file is not the store's TOML shape.
    #[error("instance store does not parse")]
    Parse,
    /// The records violate IDR-1, the directory bounds, or the id and mode
    /// vocabularies.
    #[error("instance store holds invalid creation facts")]
    Invalid,
}

impl InstanceStoreError {
    /// Stable machine-readable code for logs and exit lines.
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Io { .. } => "instance_store.io",
            Self::TooLarge => "instance_store.too_large",
            Self::Parse => "instance_store.parse",
            Self::Invalid => "instance_store.invalid",
        }
    }
}

/// The worker's instance creation-fact store file.
#[derive(Clone, Debug)]
pub struct InstanceStore {
    dir: PathBuf,
}

impl InstanceStore {
    /// Loads `IDIR_STORE_FILE` from `data_dir`; an absent file is an empty
    /// fact set (IDR-3, WST-7).
    ///
    /// # Errors
    ///
    /// A file that cannot be read, exceeds [`IDIR_STORE_MAX_BYTES`], does
    /// not parse, or fails the creation-fact checks; it is never silently
    /// discarded (IDR-3, WST-6, WST-8).
    pub fn load(data_dir: &Path) -> Result<(Self, Vec<CreationFact>), InstanceStoreError> {
        let store = Self {
            dir: data_dir.to_path_buf(),
        };
        let path = data_dir.join(IDIR_STORE_FILE);
        let bytes = match read_bounded(&path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Ok((store, Vec::new()));
            }
            Err(error) if error.kind() == io::ErrorKind::FileTooLarge => {
                return Err(InstanceStoreError::TooLarge);
            }
            Err(source) => {
                return Err(InstanceStoreError::Io {
                    path: path.clone(),
                    source,
                });
            }
        };
        let text = std::str::from_utf8(&bytes).map_err(|_| InstanceStoreError::Parse)?;
        if text.trim().is_empty() {
            return Err(InstanceStoreError::Parse);
        }
        let file: StoreFile = toml::from_str(text).map_err(|_| InstanceStoreError::Parse)?;
        let facts = decode_facts(file.instances)?;
        Ok((store, facts))
    }

    /// Atomically writes `facts` in the PAIR-18 way (IDR-3). The caller
    /// writes before publishing the matching `/instances` delta, so a
    /// failure leaves the old store untouched (IDR-11, IDR-12).
    pub(crate) fn write(&self, facts: &[CreationFact]) -> io::Result<()> {
        if facts.len() > IDIR_MAX_INSTANCES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "instance store exceeds IDIR_MAX_INSTANCES",
            ));
        }
        let mut sorted: Vec<&CreationFact> = facts.iter().collect();
        sorted.sort_by(|left, right| left.iid().cmp(right.iid()));
        let file = OutFile {
            instances: sorted
                .into_iter()
                .map(|fact| OutRecord {
                    iid: fact.iid().as_str().to_owned(),
                    app: fact.app_id().to_owned(),
                    package: fact.package_id().to_owned(),
                    mode: fact.mode().as_str().to_owned(),
                    project: fact.project().as_str().to_owned(),
                    params: fact.params().to_owned(),
                })
                .collect(),
        };
        let text = toml::to_string(&file)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "instance store lossy"))?;
        if text.len() > IDIR_STORE_MAX_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "instance store exceeds IDIR_STORE_MAX_BYTES",
            ));
        }
        crate::atomic::write_atomic(&self.dir, IDIR_STORE_FILE, text.as_bytes())
    }
}

impl CreationFactSink for InstanceStore {
    fn write_facts(&self, facts: &[CreationFact]) -> Result<(), FactStoreError> {
        self.write(facts).map_err(|_| FactStoreError)
    }
}

/// Validates every stored record and returns the facts ordered by `iid`.
fn decode_facts(records: Vec<StoreRecord>) -> Result<Vec<CreationFact>, InstanceStoreError> {
    if records.len() > IDIR_MAX_INSTANCES {
        return Err(InstanceStoreError::Invalid);
    }
    let mut ids = std::collections::BTreeSet::new();
    let mut facts = Vec::with_capacity(records.len());
    for record in records {
        let fact = decode_fact(record)?;
        if !ids.insert(fact.iid().clone()) {
            return Err(InstanceStoreError::Invalid);
        }
        facts.push(fact);
    }
    facts.sort_by(|left, right| left.iid().cmp(right.iid()));
    Ok(facts)
}

fn decode_fact(record: StoreRecord) -> Result<CreationFact, InstanceStoreError> {
    let iid = InstanceId::new(&record.iid).ok_or(InstanceStoreError::Invalid)?;
    let project = ProjectId::new(&record.project).ok_or(InstanceStoreError::Invalid)?;
    if record.mode != InstanceMode::Pane.as_str() {
        return Err(InstanceStoreError::Invalid);
    }
    if PackageId::parse(&record.package).is_err() {
        return Err(InstanceStoreError::Invalid);
    }
    CreationFact::try_new(
        iid,
        record.app,
        record.package,
        InstanceMode::Pane,
        project,
        record.params,
    )
    .map_err(|_| InstanceStoreError::Invalid)
}

/// The store file: one `[[instances]]` table per live pane-mode instance.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StoreFile {
    #[serde(default)]
    instances: Vec<StoreRecord>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StoreRecord {
    iid: String,
    app: String,
    package: String,
    mode: String,
    project: String,
    params: String,
}

/// Serialization mirror of [`StoreFile`].
#[derive(Serialize)]
struct OutFile {
    instances: Vec<OutRecord>,
}

/// Serialization mirror of one record.
#[derive(Serialize)]
struct OutRecord {
    iid: String,
    app: String,
    package: String,
    mode: String,
    project: String,
    params: String,
}

/// Reads at most [`IDIR_STORE_MAX_BYTES`] of `path`; a longer file is
/// `FileTooLarge` and is never read whole (IDR-3, WST-8).
fn read_bounded(path: &Path) -> io::Result<Vec<u8>> {
    let file = std::fs::File::open(path)?;
    let limit = u64::try_from(IDIR_STORE_MAX_BYTES).unwrap_or(u64::MAX);
    let mut bytes = Vec::new();
    file.take(limit.saturating_add(1)).read_to_end(&mut bytes)?;
    if bytes.len() > IDIR_STORE_MAX_BYTES {
        return Err(io::ErrorKind::FileTooLarge.into());
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests;
