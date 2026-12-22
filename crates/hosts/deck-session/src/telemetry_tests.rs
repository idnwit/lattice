use lattice_metrics::{Disk, Mem};

use super::*;

fn sample(cpu: Option<Vec<Option<u16>>>, disks: Vec<Option<Disk>>) -> Sample {
    let mem = Mem::try_new(1_000, 604, 396).expect("valid mem");
    Sample::try_new(0, cpu, false, Some(mem), None, disks, false, None).expect("valid sample")
}

fn history(mounts: &[&str], samples: Vec<Sample>) -> Node {
    let mounts = mounts.iter().map(|&mount| mount.to_owned()).collect();
    History::try_new(1, mounts, samples)
        .expect("valid history")
        .to_node()
}

#[test]
fn latest_sample_fills_every_value_wstat_20() {
    let disk = |used| Some(Disk::try_new(10_000, used).expect("valid disk"));
    let node = history(
        &["/data", "/", "/gone"],
        vec![sample(
            Some(vec![Some(4_000), None, Some(4_501)]),
            vec![disk(8_800), disk(4_800), None],
        )],
    );
    let telemetry = from_state(&node);
    assert_eq!(telemetry.cpu_bp(), Some(4_251), "case=cpu-skips-missing");
    assert_eq!(telemetry.mem_bp(), Some(6_040));
    assert_eq!(telemetry.root_disk_bp(), Some(4_800));
    let disks: Vec<_> = telemetry
        .disks()
        .iter()
        .map(|disk| (disk.mount(), disk.used_bp()))
        .collect();
    assert_eq!(
        disks,
        [("/data", Some(8_800)), ("/", Some(4_800)), ("/gone", None)]
    );
}

#[test]
fn share_just_below_a_half_percent_is_not_rounded_up_twice() {
    let disk = Some(Disk::try_new(1_000_000, 844_951).expect("valid disk"));
    let node = history(&["/"], vec![sample(None, vec![disk])]);
    // 84.4951% must stay below 84.50%, which would show as 85% (WSTAT-23).
    assert_eq!(from_state(&node).root_disk_bp(), Some(8_449));
}

#[test]
fn absent_readings_stay_missing_wstat_25() {
    let zero_total = Some(Disk::try_new(0, 0).expect("valid disk"));
    let node = history(&["/"], vec![sample(None, vec![zero_total])]);
    let telemetry = from_state(&node);
    assert_eq!(telemetry.cpu_bp(), None, "case=no-cpu-reading");
    assert_eq!(telemetry.root_disk_bp(), None, "case=zero-total");
    assert_eq!(telemetry.disks().len(), 1, "case=mount-stays-listed");
    assert_eq!(from_state(&history(&[], vec![])), WorkerTelemetry::empty());
}
