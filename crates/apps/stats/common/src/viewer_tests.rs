use lattice_metrics::{Disk, History, Sample};
use lattice_sync_state::encode_node;
use lattice_view_tree::{ViewTree, Widget};

use crate::viewer::ViewerLogic;

const GIB: u64 = 1024 * 1024 * 1024;

fn disk(total: u64, used: u64) -> Option<Disk> {
    Some(Disk::try_new(total, used).expect("valid disk"))
}

fn history_bytes(mounts: &[&str], disks: Vec<Option<Disk>>, disks_truncated: bool) -> Vec<u8> {
    let sample = Sample::try_new(0, None, false, None, None, disks, disks_truncated, None)
        .expect("valid sample");
    let history = History::try_new(
        1_700_000_000_000,
        mounts.iter().map(|mount| (*mount).to_owned()).collect(),
        vec![sample],
    )
    .expect("valid history");
    encode_node(&history.to_node())
}

fn viewer_with(mounts: &[&str], disks: Vec<Option<Disk>>, truncated: bool) -> ViewerLogic {
    let mut viewer = ViewerLogic::new();
    viewer
        .load(&history_bytes(mounts, disks, truncated))
        .expect("load");
    viewer
}

fn node_text<'a>(tree: &'a ViewTree, key: &str) -> Option<&'a str> {
    tree.nodes
        .iter()
        .find(|node| node.key == key)
        .and_then(|node| match &node.widget {
            Widget::Text { text, .. } => Some(text.as_str()),
            _ => None,
        })
}

fn disk_row_keys(tree: &ViewTree) -> Vec<&str> {
    tree.nodes
        .iter()
        .map(|node| node.key.as_str())
        .filter(|key| key.starts_with("stats.disk."))
        .collect()
}

#[test]
fn missing_disk_row_renders_em_dash_never_zero_wstat_14_wstat_15() {
    let viewer = viewer_with(
        &["/", "/boot"],
        vec![disk(100 * GIB, 10 * GIB), None],
        false,
    );
    let tree = viewer.tree();
    assert_eq!(node_text(&tree, "stats.disk.1"), Some("/boot —"));
}

#[test]
fn zero_total_disk_row_shows_missing_percent_not_zero_percent() {
    let viewer = viewer_with(&["/zero"], vec![disk(0, 0)], false);
    assert_eq!(
        node_text(&viewer.tree(), "stats.disk.0"),
        Some("/zero 0 B / 0 B [░░░░░░░░] —")
    );
}

#[test]
fn truncated_note_shows_muted_when_disks_truncated_wstat_12() {
    let mounts: Vec<String> = (0..lattice_metrics::MX_MAX_MOUNTS)
        .map(|index| format!("/mnt{index}"))
        .collect();
    let mount_refs: Vec<&str> = mounts.iter().map(String::as_str).collect();
    let disks = vec![None; lattice_metrics::MX_MAX_MOUNTS];
    let viewer = viewer_with(&mount_refs, disks, true);
    let tree = viewer.tree();
    assert_eq!(
        node_text(&tree, "stats.disks.truncated"),
        Some("Disk list truncated")
    );
    let node = tree
        .nodes
        .iter()
        .find(|node| node.key == "stats.disks.truncated")
        .expect("truncated node");
    assert!(matches!(
        node.widget,
        Widget::Text {
            tone: lattice_view_tree::Tone::Muted,
            ..
        }
    ));
}

#[test]
fn disk_rows_keep_mounts_order_and_keys_wstat_12() {
    let viewer = viewer_with(
        &["/", "/boot", "/data"],
        vec![disk(100 * GIB, 10 * GIB), None, disk(100 * GIB, 99 * GIB)],
        false,
    );
    let tree = viewer.tree();
    assert_eq!(
        disk_row_keys(&tree),
        vec!["stats.disk.0", "stats.disk.1", "stats.disk.2"]
    );
    assert_eq!(
        node_text(&tree, "stats.disk.2"),
        Some("/data 99.0 GiB / 100.0 GiB [████████] 99%")
    );
}
