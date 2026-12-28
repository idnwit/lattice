//! `<data_dir>/shortcuts.toml`: the deck's changed bindings (SC-19 to SC-22).

use std::path::Path;

use lattice_deck_gpui::ShortcutStore;
use lattice_deck_gpui::shortcuts::{Platform, Shortcuts};

use crate::data_file::DataFile;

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
    let (shortcuts, mut file) = load(data_dir, platform);
    let store: ShortcutStore = Box::new(move |shortcuts| save(&mut file, shortcuts));
    (shortcuts, store)
}

/// Reads the bindings; anything unusable falls back to its default (SC-21).
fn load(data_dir: &Path, platform: Platform) -> (Shortcuts, DataFile) {
    let (mut file, table) = DataFile::open(data_dir, SHORTCUTS_FILE);
    let (shortcuts, rejected) = Shortcuts::load(&entries(table), platform);
    for entry in &rejected {
        file.mark_damaged();
        tracing::warn!(
            entry = entry.name,
            reason = entry.reason,
            "shortcut fell back to its default"
        );
    }
    (shortcuts, file)
}

/// The table as name and value pairs; a non-text value is an invalid one.
fn entries(table: toml::Table) -> Vec<(String, String)> {
    let pair = |(name, value): (String, toml::Value)| match value {
        toml::Value::String(value) => (name, value),
        _ => (name, String::new()),
    };
    table.into_iter().map(pair).collect()
}

/// Replaces the file with the changed bindings; `false` when that failed.
fn save(file: &mut DataFile, shortcuts: &Shortcuts) -> bool {
    let table: toml::Table = shortcuts
        .entries()
        .into_iter()
        .map(|(name, value)| (name.to_owned(), toml::Value::String(value)))
        .collect();
    file.write(&table)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Where a file that did not load whole is kept (SC-21).
    const BACKUP_FILE: &str = "shortcuts.toml.bak";

    fn written(dir: &Path, text: &str) -> Shortcuts {
        std::fs::write(dir.join(SHORTCUTS_FILE), text).expect("write");
        reread(dir)
    }

    fn reread(dir: &Path) -> Shortcuts {
        load(dir, Platform::Other).0
    }

    fn stored(dir: &Path, shortcuts: &Shortcuts) -> bool {
        save(&mut load(dir, Platform::Other).1, shortcuts)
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
        assert!(stored(dir.path(), &loaded), "case=saved");
        assert_eq!(reread(dir.path()), loaded, "case=reread");
        let text = std::fs::read_to_string(dir.path().join(SHORTCUTS_FILE)).expect("text");
        assert_eq!(text, "new_tab = \"f9\"\noption_key = \"text\"\n");
        assert!(stored(dir.path(), &Shortcuts::default()), "case=defaults");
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
        assert!(
            !stored(unreadable.path(), &loaded),
            "case=write fails sc_20"
        );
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
            let (shortcuts, mut store) = open(dir.path());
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
        let (shortcuts, mut store) = open(dir.path());
        assert!(store(&shortcuts));
        assert!(!dir.path().join(BACKUP_FILE).exists());
    }

    #[test]
    fn a_failed_copy_leaves_the_file_alone_sc_21() {
        let dir = tempfile::tempdir().expect("temp dir");
        let original = "new_tab = ";
        std::fs::write(dir.path().join(SHORTCUTS_FILE), original).expect("write");
        std::fs::create_dir(dir.path().join(BACKUP_FILE)).expect("directory");
        let (shortcuts, mut store) = open(dir.path());
        assert!(!store(&shortcuts));
        let kept = std::fs::read_to_string(dir.path().join(SHORTCUTS_FILE)).expect("text");
        assert_eq!(kept, original);
    }

    #[test]
    fn the_backup_holds_what_the_first_write_replaces_sc_26() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join(SHORTCUTS_FILE);
        std::fs::write(&path, "new_tab = ").expect("write");
        std::fs::create_dir(dir.path().join(BACKUP_FILE)).expect("directory");
        let (shortcuts, mut store) = open(dir.path());
        assert!(!store(&shortcuts), "case=no backup");
        std::fs::remove_dir(dir.path().join(BACKUP_FILE)).expect("remove");
        let repaired = "new_tab = \"f9\"\n";
        std::fs::write(&path, repaired).expect("repair by hand");
        assert!(store(&shortcuts), "case=first write");
        assert!(store(&shortcuts), "case=second write");
        let backup = std::fs::read_to_string(dir.path().join(BACKUP_FILE)).expect("backup");
        assert_eq!(backup, repaired);
    }

    #[test]
    fn a_damaged_file_that_became_unreadable_is_not_replaced_sc_27() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join(SHORTCUTS_FILE);
        std::fs::write(&path, "new_tab = ").expect("write");
        let (shortcuts, mut store) = open(dir.path());
        std::fs::remove_file(&path).expect("remove");
        std::os::unix::fs::symlink(&path, &path).expect("a link to itself");
        assert!(!store(&shortcuts));
        let kind = std::fs::symlink_metadata(&path).expect("still there");
        assert!(kind.is_symlink());
    }
}
