use lattice_deck_model::{DiskTelemetry, WorkerTelemetry};

use super::*;
use crate::describe::glyph::GlyphShape;

#[test]
fn level_follows_the_shown_percent_wstat_23() {
    let cases = [
        (0, "0%", UsageLevel::Normal),
        (8_449, "84%", UsageLevel::Normal),
        (8_450, "85%", UsageLevel::High),
        (9_449, "94%", UsageLevel::High),
        (9_450, "95%", UsageLevel::Critical),
        (10_000, "100%", UsageLevel::Critical),
        (u16::MAX, "100%", UsageLevel::Critical),
    ];
    for (bp, text, level) in cases {
        let usage = describe_usage(Some(bp));
        assert_eq!(
            (usage.text.as_str(), usage.level),
            (text, level),
            "case={bp}"
        );
    }
}

#[test]
fn every_raised_level_has_its_own_mark_shape_wstat_24() {
    assert_eq!(UsageLevel::Normal.mark(), None);
    let shape = |level: UsageLevel| level.mark().map(|mark| mark.shape);
    assert_eq!(shape(UsageLevel::High), Some(GlyphShape::Bar));
    assert_eq!(shape(UsageLevel::Critical), Some(GlyphShape::Square));
}

#[test]
fn missing_values_show_a_dash_and_no_level_wstat_25() {
    let desc = describe_worker_stats(&WorkerTelemetry::new(None, Some(100)).with_disks(
        vec![DiskTelemetry::new("/data".to_owned(), Some(9_900))],
        false,
    ));
    assert_eq!(desc.cpu, describe_usage(None));
    assert_eq!(desc.cpu.text, "—");
    assert_eq!(desc.cpu.level, UsageLevel::Normal);
    assert_eq!(desc.disk.text, "—", "case=no-root-mount");
    assert_eq!(desc.aria(), "CPU —, RAM 1%, disk / —");
}

#[test]
fn disk_rows_keep_mount_order_and_missing_mounts_wstat_26() {
    let disks = vec![
        DiskTelemetry::new("/data".to_owned(), Some(8_800)),
        DiskTelemetry::new("/".to_owned(), Some(4_800)),
        DiskTelemetry::new("/a\nb".to_owned(), None),
    ];
    let desc = describe_worker_stats(&WorkerTelemetry::empty().with_disks(disks, true));
    let rows: Vec<_> = desc
        .disks
        .iter()
        .map(|row| (row.mount.as_str(), row.usage.text.as_str()))
        .collect();
    assert_eq!(rows, [("/data", "88%"), ("/", "48%"), ("/a\u{FFFD}b", "—")]);
    assert_eq!(desc.disk.text, "48%");
    assert!(desc.disks_truncated);
}
