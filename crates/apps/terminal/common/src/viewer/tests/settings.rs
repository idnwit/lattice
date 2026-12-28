//! TSET-1 to TSET-3: the font size of the settings snapshot.

use std::collections::BTreeMap;

use lattice_app_package::{SettingDecl, SettingValue, SettingsSnapshot};
use lattice_input_events::MouseButton;

use super::lab::Lab;
use crate::DEFAULT_FONT_SIZE;

/// The settings the package really declares.
fn declared() -> Vec<SettingDecl> {
    let manifest = include_str!("../../../../package/manifest.toml");
    let manifest = lattice_app_package_build::manifest_from_toml(manifest).expect("manifest");
    manifest.settings().to_vec()
}

fn snapshot(font_size: i64) -> Vec<u8> {
    let overrides = BTreeMap::from([("font_size".to_owned(), SettingValue::Int(font_size))]);
    let snapshot = SettingsSnapshot::resolve(&declared(), &overrides).expect("resolves");
    snapshot.encode()
}

/// A snapshot of one `name` in the ST-37 postcard encoding, whatever its value.
fn raw(name: &str, value: &[u8]) -> Vec<u8> {
    let mut bytes = vec![1, u8::try_from(name.len()).expect("short name")];
    bytes.extend_from_slice(name.as_bytes());
    bytes.extend_from_slice(value);
    bytes
}

#[test]
fn the_fallback_font_size_is_the_declared_default() {
    let declared = declared();
    let font_size = declared
        .iter()
        .find(|setting| setting.name() == "font_size");
    let default = font_size.expect("declared").default_value();
    assert_eq!(default, &SettingValue::Int(DEFAULT_FONT_SIZE.into()));
}

#[test]
fn tset_1_the_node_uses_the_font_size_of_the_latest_snapshot() {
    let mut lab = Lab::numbered(20, 4, 20);
    for size in [8, 20, 32, 13] {
        lab.viewer.settings_changed(&snapshot(size));
        assert_eq!(i64::from(lab.view().font_size), size);
    }
}

#[test]
fn tset_2_an_unusable_snapshot_gives_the_default() {
    // Zigzag integers: 7 is 14, 33 is 66, and -1 is 1.
    for (case, bytes) in [
        ("empty", Vec::new()),
        ("no-entries", vec![0]),
        ("garbage", b"\xff\xff".to_vec()),
        ("other-setting", raw("scroll_speed", &[1, 40])),
        ("below", raw("font_size", &[1, 14])),
        ("above", raw("font_size", &[1, 66])),
        ("negative", raw("font_size", &[1, 1])),
        ("not-an-int", raw("font_size", &[0, 1])),
    ] {
        let mut lab = Lab::numbered(20, 4, 20);
        lab.viewer.settings_changed(&snapshot(20));
        assert_eq!(lab.view().font_size, 20, "case={case}");
        lab.viewer.settings_changed(&bytes);
        assert_eq!(lab.view().font_size, DEFAULT_FONT_SIZE, "case={case}");
    }
}

#[test]
fn tset_3_a_changed_font_size_keeps_the_scroll_position_and_selection() {
    let mut lab = Lab::numbered(20, 4, 20);
    lab.wheel_3(MouseButton::WheelUp);
    lab.answer();
    lab.drag((0, 0), (1, 1));
    let before = lab.view();
    assert_eq!(before.scrolled_rows, 3);
    assert!(before.selection.is_some());
    lab.viewer.settings_changed(&snapshot(20));
    let after = lab.view();
    assert_eq!(after.font_size, 20);
    assert_eq!(after.lines, before.lines);
    assert_eq!(after.scrolled_rows, before.scrolled_rows);
    assert_eq!(after.selection, before.selection);
}
