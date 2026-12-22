//! `<data_dir>/shortcuts.toml`: the deck's changed bindings (SC-19 to SC-22).

use std::io::ErrorKind;
use std::path::Path;
use std::rc::Rc;

use lattice_deck_gpui::ShortcutStore;
use lattice_deck_gpui::shortcuts::{Platform, Shortcuts};
use lattice_pairing::write_atomic;

/// The shortcuts filename.
const SHORTCUTS_FILE: &str = "shortcuts.toml";
/// Where a file that did not load whole is kept (SC-21).
const BACKUP_FILE: &str = "shortcuts.toml.bak";

/// The file as it was read, when not all of it could be used.
enum Damage {
    /// Nothing is lost by writing.
    None,
    /// These bytes go to the backup before the first write.
    Keep(Vec<u8>),
    /// The content is unknown, so the file is never replaced.
    Unreadable,
}

/// Reads the bindings once, at start (SC-22), and returns the store that
/// writes later changes.
pub(crate) fn open(data_dir: &Path) -> (Shortcuts, ShortcutStore) {
    let platform = if cfg!(target_os = "macos") {
        Platform::Mac
    } else {
        Platform::Other
    };
    let (shortcuts, damage) = load(data_dir, platform);
    let dir = data_dir.to_path_buf();
    let store: ShortcutStore =
        Rc::new(move |shortcuts| back_up(&dir, &damage) && save(&dir, shortcuts));
    (shortcuts, store)
}

/// Reads the bindings; anything unusable falls back to its default (SC-21).
fn load(data_dir: &Path, platform: Platform) -> (Shortcuts, Damage) {
    let bytes = match std::fs::read(data_dir.join(SHORTCUTS_FILE)) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == ErrorKind::NotFound => {
            return (Shortcuts::default(), Damage::None);
        }
        Err(error) => {
            tracing::warn!(detail = %error, "shortcuts file unreadable, using the defaults");
            return (Shortcuts::default(), Damage::Unreadable);
        }
    };
    let entries = match std::str::from_utf8(&bytes)
        .map_err(|_| "not UTF-8")
        .and_then(entries)
    {
        Ok(entries) => entries,
        Err(detail) => {
            tracing::warn!(detail, "shortcuts file unusable, using the defaults");
            return (Shortcuts::default(), Damage::Keep(bytes));
        }
    };
    let (shortcuts, rejected) = Shortcuts::load(&entries, platform);
    for entry in &rejected {
        tracing::warn!(
            entry = entry.name,
            reason = entry.reason,
            "shortcut fell back to its default"
        );
    }
    let damage = if rejected.is_empty() {
        Damage::None
    } else {
        Damage::Keep(bytes)
    };
    (shortcuts, damage)
}

/// Copies a damaged file aside while it is still in place; `false` means the
/// file must not be replaced.
fn back_up(data_dir: &Path, damage: &Damage) -> bool {
    let original = match damage {
        Damage::None => return true,
        Damage::Keep(original) => original,
        Damage::Unreadable => {
            tracing::error!("shortcuts file was unreadable and is not replaced");
            return false;
        }
    };
    // After the first write the file differs, and the backup stays.
    let in_place =
        std::fs::read(data_dir.join(SHORTCUTS_FILE)).is_ok_and(|current| current == *original);
    if !in_place {
        return true;
    }
    match write_atomic(data_dir, BACKUP_FILE, original) {
        Ok(()) => true,
        Err((_, error)) => {
            tracing::error!(detail = %error, "shortcuts backup failed");
            false
        }
    }
}

/// The file as name and value pairs; a non-text value is an invalid one.
fn entries(text: &str) -> Result<Vec<(String, String)>, &'static str> {
    let table: toml::Table = toml::from_str(text).map_err(|_| "not TOML")?;
    let pair = |(name, value): (String, toml::Value)| match value {
        toml::Value::String(value) => (name, value),
        _ => (name, String::new()),
    };
    Ok(table.into_iter().map(pair).collect())
}

/// Replaces the file with the changed bindings; `false` when that failed.
fn save(data_dir: &Path, shortcuts: &Shortcuts) -> bool {
    match write(data_dir, shortcuts) {
        Ok(()) => true,
        Err(detail) => {
            tracing::error!(detail, "shortcuts file write failed");
            false
        }
    }
}

fn write(data_dir: &Path, shortcuts: &Shortcuts) -> Result<(), String> {
    let table: toml::Table = shortcuts
        .entries()
        .into_iter()
        .map(|(name, value)| (name.to_owned(), toml::Value::String(value)))
        .collect();
    let text = toml::to_string(&table).map_err(|error| error.to_string())?;
    write_atomic(data_dir, SHORTCUTS_FILE, text.as_bytes()).map_err(|(_, error)| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn written(dir: &Path, text: &str) -> Shortcuts {
        std::fs::write(dir.join(SHORTCUTS_FILE), text).expect("write");
        reread(dir)
    }

    fn reread(dir: &Path) -> Shortcuts {
        load(dir, Platform::Other).0
    }

    #[test]
    fn a_missing_file_gives_the_defaults() {
        let dir = tempfile::tempdir().expect("temp dir");
        assert_eq!(reread(dir.path()), Shortcuts::default());
    }

    #[test]
    fn saved_changes_load_again_sc_19() {
        let dir = tempfile::tempdir().expect("temp dir");
        let loaded = written(dir.path(), "new_tab = \"f9\"\noption_key = \"text\"\n");
        assert_eq!(loaded.entries().len(), 2, "case=loaded");
        std::fs::remove_file(dir.path().join(SHORTCUTS_FILE)).expect("remove");
        assert!(save(dir.path(), &loaded), "case=saved");
        assert_eq!(reread(dir.path()), loaded, "case=reread");
        let text = std::fs::read_to_string(dir.path().join(SHORTCUTS_FILE)).expect("text");
        assert_eq!(text, "new_tab = \"f9\"\noption_key = \"text\"\n");
        assert!(save(dir.path(), &Shortcuts::default()), "case=defaults");
        let text = std::fs::read_to_string(dir.path().join(SHORTCUTS_FILE)).expect("text");
        assert_eq!(text, "", "case=only changes are stored");
    }

    #[test]
    fn a_bad_entry_or_file_falls_back_to_defaults_sc_21() {
        let dir = tempfile::tempdir().expect("temp dir");
        let text = "new_tab = \"f9\"\nsettings = 7\nfly = \"f2\"\ncopy = \"ctrl+c\"\n";
        let loaded = written(dir.path(), text);
        assert_eq!(loaded.entries(), [("new_tab", "f9".to_owned())]);
        assert_eq!(written(dir.path(), "new_tab = "), Shortcuts::default());
        let unreadable = tempfile::tempdir().expect("temp dir");
        std::fs::create_dir(unreadable.path().join(SHORTCUTS_FILE)).expect("directory");
        let loaded = reread(unreadable.path());
        assert_eq!(loaded, Shortcuts::default());
        assert!(!save(unreadable.path(), &loaded), "case=write fails sc_20");
    }

    #[test]
    fn a_damaged_file_is_copied_before_the_first_write_sc_21() {
        let cases: [(&str, &[u8]); 3] = [
            ("syntax", b"new_tab = \"f9\"\nsettings = "),
            ("entry", b"new_tab = \"f9\"\nfly = \"f2\"\n"),
            ("bytes", b"new_tab = \"\xff\"\n"),
        ];
        for (case, original) in cases {
            let dir = tempfile::tempdir().expect("temp dir");
            std::fs::write(dir.path().join(SHORTCUTS_FILE), original).expect("write");
            let (shortcuts, store) = open(dir.path());
            assert!(store(&shortcuts), "case={case}");
            assert!(store(&shortcuts), "case={case} second write");
            let backup = std::fs::read(dir.path().join(BACKUP_FILE)).expect("backup");
            assert_eq!(backup, original, "case={case}");
        }
    }

    #[test]
    fn a_clean_file_gets_no_backup() {
        let dir = tempfile::tempdir().expect("temp dir");
        std::fs::write(dir.path().join(SHORTCUTS_FILE), "new_tab = \"f9\"\n").expect("write");
        let (shortcuts, store) = open(dir.path());
        assert!(store(&shortcuts));
        assert!(!dir.path().join(BACKUP_FILE).exists());
    }

    #[test]
    fn a_failed_copy_leaves_the_file_alone_sc_21() {
        let dir = tempfile::tempdir().expect("temp dir");
        let original = "new_tab = ";
        std::fs::write(dir.path().join(SHORTCUTS_FILE), original).expect("write");
        std::fs::create_dir(dir.path().join(BACKUP_FILE)).expect("directory");
        let (shortcuts, store) = open(dir.path());
        assert!(!store(&shortcuts));
        let kept = std::fs::read_to_string(dir.path().join(SHORTCUTS_FILE)).expect("text");
        assert_eq!(kept, original);
    }
}
