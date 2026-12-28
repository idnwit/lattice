use lattice_terminal_package::{APP_ID, PACKAGE_BYTES};

use super::*;

const BACKUP_FILE: &str = "app-settings.toml.bak";
const FONT: &str = "font_size";
const SPEED: &str = "scroll_speed";

fn declared() -> Vec<SettingDecl> {
    let package = lattice_app_package::Package::decode(PACKAGE_BYTES).expect("terminal package");
    package.manifest().settings().to_vec()
}

fn open(dir: &Path) -> (SettingsFile, Overrides) {
    SettingsFile::open(dir, APP_ID, &declared())
}

fn holding(text: &[u8]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("temp dir");
    std::fs::write(dir.path().join(SETTINGS_FILE), text).expect("write");
    dir
}

fn text(dir: &Path) -> String {
    std::fs::read_to_string(dir.join(SETTINGS_FILE)).expect("text")
}

fn values(values: &[(&str, i64)]) -> Overrides {
    let owned = |(name, value): &(&str, i64)| ((*name).to_owned(), SettingValue::Int(*value));
    values.iter().map(owned).collect()
}

#[test]
fn st_58_st_59_st_60_changes_are_written_and_read_again() {
    let dir = tempfile::tempdir().expect("temp dir");
    let (mut file, overrides) = open(dir.path());
    assert_eq!(overrides, values(&[]), "case=missing file");
    let both = values(&[(FONT, 16), (SPEED, 150)]);
    assert!(file.save(APP_ID, FONT, &both));
    assert_eq!(
        text(dir.path()),
        "\"dev.lattice.terminal.font_size\" = 16\n\"dev.lattice.terminal.scroll_speed\" = 150\n"
    );
    assert_eq!(open(dir.path()).1, both, "case=read again");
    assert!(file.save(APP_ID, FONT, &values(&[])));
    assert_eq!(text(dir.path()), "", "case=only overrides are stored");
    assert!(!dir.path().join(BACKUP_FILE).exists(), "case=no backup");
}

#[test]
fn st_59_a_stored_default_is_no_override() {
    let dir = holding(b"\"dev.lattice.terminal.font_size\" = 13\n");
    let (mut file, overrides) = open(dir.path());
    assert_eq!(overrides, values(&[]));
    assert!(file.save(APP_ID, SPEED, &values(&[(SPEED, 50)])));
    assert_eq!(
        text(dir.path()),
        "\"dev.lattice.terminal.scroll_speed\" = 50\n"
    );
}

#[test]
fn st_63_st_64_st_65_an_invalid_value_falls_back_and_stays_until_changed() {
    for (case, bad) in [
        ("above", "33"),
        ("below", "7"),
        ("text", "\"16\""),
        ("float", "16.0"),
        ("list", "[16]"),
    ] {
        let original = format!(
            "\"dev.lattice.terminal.font_size\" = {bad}\n\"dev.lattice.terminal.scroll_speed\" = 50\n"
        );
        let dir = holding(original.as_bytes());
        let (mut file, overrides) = open(dir.path());
        assert_eq!(overrides, values(&[(SPEED, 50)]), "case={case}");
        assert!(file.save(APP_ID, SPEED, &values(&[(SPEED, 75)])));
        let backup = std::fs::read_to_string(dir.path().join(BACKUP_FILE)).expect("backup");
        assert_eq!(backup, original, "case={case}");
        assert_eq!(
            text(dir.path()),
            original.replace("= 50", "= 75"),
            "case={case}"
        );
        assert!(file.save(APP_ID, FONT, &values(&[(SPEED, 75)])));
        assert_eq!(
            text(dir.path()),
            "\"dev.lattice.terminal.scroll_speed\" = 75\n",
            "case={case} after reset"
        );
        let backup = std::fs::read_to_string(dir.path().join(BACKUP_FILE)).expect("backup");
        assert_eq!(backup, original, "case={case} backup stays");
    }
}

#[test]
fn st_64_unknown_keys_survive_and_need_no_backup() {
    let unknown = "\"dev.lattice.terminal.later\" = [1, 2]\n\"dev.other.app.theme\" = \"x\"\n";
    let dir = holding(unknown.as_bytes());
    let (mut file, overrides) = open(dir.path());
    assert_eq!(overrides, values(&[]));
    assert!(file.save(APP_ID, FONT, &values(&[(FONT, 20)])));
    let (_, overrides) = open(dir.path());
    assert_eq!(overrides, values(&[(FONT, 20)]));
    let table: toml::Table = toml::from_str(&text(dir.path())).expect("TOML");
    assert_eq!(table.len(), 3);
    assert_eq!(table["dev.other.app.theme"].as_str(), Some("x"));
    assert!(!dir.path().join(BACKUP_FILE).exists());
}

#[test]
fn st_63_st_65_a_file_that_is_not_toml_is_backed_up_whole() {
    let cases: [&[u8]; 2] = [b"\"dev.lattice.terminal.font_size\" = ", b"a = \"\xff\"\n"];
    for original in cases {
        let dir = holding(original);
        let (mut file, overrides) = open(dir.path());
        assert_eq!(overrides, values(&[]));
        for size in [14, 15] {
            assert!(file.save(APP_ID, FONT, &values(&[(FONT, size)])));
        }
        let backup = std::fs::read(dir.path().join(BACKUP_FILE)).expect("backup");
        assert_eq!(backup, original);
        assert_eq!(open(dir.path()).1, values(&[(FONT, 15)]));
    }
}

#[test]
fn st_61_st_66_a_file_that_cannot_be_saved_first_is_never_replaced() {
    let original = "\"dev.lattice.terminal.font_size\" = 99\n";
    let dir = holding(original.as_bytes());
    std::fs::create_dir(dir.path().join(BACKUP_FILE)).expect("directory");
    let (mut file, _) = open(dir.path());
    assert!(
        !file.save(APP_ID, FONT, &values(&[(FONT, 20)])),
        "case=no backup"
    );
    assert_eq!(text(dir.path()), original);
    let unreadable = tempfile::tempdir().expect("temp dir");
    std::fs::create_dir(unreadable.path().join(SETTINGS_FILE)).expect("directory");
    let (mut file, overrides) = open(unreadable.path());
    assert_eq!(overrides, values(&[]));
    assert!(
        !file.save(APP_ID, FONT, &values(&[(FONT, 20)])),
        "case=unreadable"
    );
}

#[test]
fn st_65_the_backup_holds_what_the_first_write_replaces() {
    let repaired = "\"dev.lattice.terminal.font_size\" = 22\n";
    for damaged in [
        &b"\"dev.lattice.terminal.font_size\" = "[..],
        b"\"dev.lattice.terminal.font_size\" = 99\n",
    ] {
        let dir = holding(damaged);
        let (mut file, _) = open(dir.path());
        std::fs::write(dir.path().join(SETTINGS_FILE), repaired).expect("repair by hand");
        for size in [14, 15] {
            assert!(file.save(APP_ID, FONT, &values(&[(FONT, size)])));
        }
        let backup = std::fs::read_to_string(dir.path().join(BACKUP_FILE)).expect("backup");
        assert_eq!(backup, repaired);
        assert_eq!(open(dir.path()).1, values(&[(FONT, 15)]));
    }
}

#[test]
fn st_66_a_damaged_file_that_became_unreadable_is_not_replaced() {
    let dir = holding(b"\"dev.lattice.terminal.font_size\" = ");
    let path = dir.path().join(SETTINGS_FILE);
    let (mut file, _) = open(dir.path());
    std::fs::remove_file(&path).expect("remove");
    std::os::unix::fs::symlink(&path, &path).expect("a link to itself");
    assert!(!file.save(APP_ID, FONT, &values(&[(FONT, 14)])));
    let kind = std::fs::symlink_metadata(&path).expect("still there");
    assert!(kind.is_symlink());
}

#[test]
fn st_68_a_damaged_file_that_is_gone_needs_no_backup() {
    let dir = holding(b"\"dev.lattice.terminal.font_size\" = ");
    let (mut file, _) = open(dir.path());
    std::fs::remove_file(dir.path().join(SETTINGS_FILE)).expect("remove");
    assert!(file.save(APP_ID, FONT, &values(&[(FONT, 14)])));
    assert_eq!(open(dir.path()).1, values(&[(FONT, 14)]));
    assert!(!dir.path().join(BACKUP_FILE).exists());
}

#[test]
fn st_67_files_of_older_versions_are_left_alone() {
    let old = "\"dev.lattice.terminal.font_size\" = 20\n";
    let dir = tempfile::tempdir().expect("temp dir");
    std::fs::create_dir(dir.path().join("deck")).expect("directory");
    for name in ["settings.toml", "deck/settings.toml"] {
        std::fs::write(dir.path().join(name), old).expect("write");
    }
    let (mut file, overrides) = open(dir.path());
    assert_eq!(overrides, values(&[]));
    assert!(file.save(APP_ID, FONT, &values(&[(FONT, 14)])));
    for name in ["settings.toml", "deck/settings.toml"] {
        let kept = std::fs::read_to_string(dir.path().join(name)).expect("text");
        assert_eq!(kept, old, "case={name}");
    }
}
