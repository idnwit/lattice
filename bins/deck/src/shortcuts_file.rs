//! `<data_dir>/shortcuts.toml`: the deck's changed bindings (SC-19 to SC-22).

use std::io::ErrorKind;
use std::path::Path;
use std::rc::Rc;

use lattice_deck_gpui::ShortcutStore;
use lattice_deck_gpui::shortcuts::{Platform, Shortcuts};
use lattice_pairing::write_atomic;

/// The shortcuts filename.
const SHORTCUTS_FILE: &str = "shortcuts.toml";

/// Reads the bindings once, at start (SC-22), and returns the store that
/// writes later changes.
pub(crate) fn open(data_dir: &Path) -> (Shortcuts, ShortcutStore) {
    let platform = if cfg!(target_os = "macos") {
        Platform::Mac
    } else {
        Platform::Other
    };
    let dir = data_dir.to_path_buf();
    let store: ShortcutStore = Rc::new(move |shortcuts| save(&dir, shortcuts));
    (load(data_dir, platform), store)
}

/// Reads the bindings; anything unusable falls back to its default (SC-21).
fn load(data_dir: &Path, platform: Platform) -> Shortcuts {
    let entries = match std::fs::read_to_string(data_dir.join(SHORTCUTS_FILE)) {
        Ok(text) => entries(&text),
        Err(error) if error.kind() == ErrorKind::NotFound => return Shortcuts::default(),
        Err(error) => Err(error.to_string()),
    };
    let entries = match entries {
        Ok(entries) => entries,
        Err(detail) => {
            tracing::warn!(detail, "shortcuts file unreadable, using the defaults");
            return Shortcuts::default();
        }
    };
    let (shortcuts, rejected) = Shortcuts::load(&entries, platform);
    for entry in rejected {
        tracing::warn!(
            entry = entry.name,
            reason = entry.reason,
            "shortcut fell back to its default"
        );
    }
    shortcuts
}

/// The file as name and value pairs; a non-text value is an invalid one.
fn entries(text: &str) -> Result<Vec<(String, String)>, String> {
    let table: toml::Table = toml::from_str(text).map_err(|_| "not TOML".to_owned())?;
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
        load(dir, Platform::Other)
    }

    #[test]
    fn a_missing_file_gives_the_defaults() {
        let dir = tempfile::tempdir().expect("temp dir");
        assert_eq!(load(dir.path(), Platform::Other), Shortcuts::default());
    }

    #[test]
    fn saved_changes_load_again_sc_19() {
        let dir = tempfile::tempdir().expect("temp dir");
        let loaded = written(dir.path(), "new_tab = \"f9\"\noption_key = \"text\"\n");
        assert_eq!(loaded.entries().len(), 2, "case=loaded");
        std::fs::remove_file(dir.path().join(SHORTCUTS_FILE)).expect("remove");
        assert!(save(dir.path(), &loaded), "case=saved");
        assert_eq!(load(dir.path(), Platform::Other), loaded, "case=reread");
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
        let loaded = load(unreadable.path(), Platform::Other);
        assert_eq!(loaded, Shortcuts::default());
        assert!(!save(unreadable.path(), &loaded), "case=write fails sc_20");
    }
}
