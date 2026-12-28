//! One TOML file of the data dir that the user may also edit by hand: a
//! content that cannot be used is never lost.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use lattice_pairing::write_atomic;

/// The file, and whether its content is still to be copied aside.
pub(crate) struct DataFile {
    dir: PathBuf,
    name: &'static str,
    /// Not all of the file could be used, and it was not replaced since.
    damaged: bool,
}

impl DataFile {
    /// Reads `name` as a table; a missing or unusable file is empty.
    pub(crate) fn open(data_dir: &Path, name: &'static str) -> (Self, toml::Table) {
        let mut file = Self {
            dir: data_dir.to_path_buf(),
            name,
            damaged: false,
        };
        let table = match std::fs::read_to_string(data_dir.join(name)) {
            Ok(text) => toml::from_str(&text).map_err(|_| "not TOML".to_owned()),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(toml::Table::new()),
            Err(error) => Err(error.to_string()),
        };
        let table = table.unwrap_or_else(|detail| {
            tracing::warn!(
                file = name,
                detail,
                "data file unusable, using the defaults"
            );
            file.mark_damaged();
            toml::Table::new()
        });
        (file, table)
    }

    /// Reports an entry the deck does not use.
    pub(crate) fn mark_damaged(&mut self) {
        self.damaged = true;
    }

    /// Replaces the file with `table`; `false` when it was not replaced. The
    /// first write to a damaged file copies aside what it replaces.
    pub(crate) fn write(&mut self, table: &toml::Table) -> bool {
        let replaced =
            if self.damaged { self.back_up() } else { Ok(()) }.and_then(|()| self.replace(table));
        match replaced {
            Ok(()) => self.damaged = false,
            Err(detail) => {
                tracing::error!(file = self.name, detail, "data file not replaced");
                return false;
            }
        }
        true
    }

    /// Copies what is on disk now, which can be newer than what was read.
    fn back_up(&self) -> Result<(), String> {
        let current = match std::fs::read(self.dir.join(self.name)) {
            Ok(current) => current,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(format!("no backup: {error}")),
        };
        write_atomic(&self.dir, &format!("{}.bak", self.name), &current)
            .map_err(|(_, error)| format!("no backup: {error}"))
    }

    fn replace(&self, table: &toml::Table) -> Result<(), String> {
        let text = toml::to_string(table).map_err(|error| error.to_string())?;
        write_atomic(&self.dir, self.name, text.as_bytes()).map_err(|(_, error)| error.to_string())
    }
}
