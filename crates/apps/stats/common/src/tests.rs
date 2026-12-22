use lattice_metrics::MX_MAX_MOUNT_PATH_BYTES;
use lattice_sync_state::encode_node;

use crate::mounts::{MAX_POOL_DATASETS, combine_usage, parse_disk_groups, parse_proc_mountinfo};
use crate::proc_parse::DiskUsage;
use crate::proc_parse::{
    compute_cpu_shares, format_bytes_binary, parse_proc_loadavg, parse_proc_meminfo,
    parse_proc_stat, summary_from_state,
};
use crate::runner::{DiskReading, ProcReadings, RunnerLogic};
use crate::viewer::ViewerLogic;

const STAT_T0: &str = "\
cpu  100 0 100 800 0 0 0 0 0 0
cpu0 50 0 50 400 0 0 0 0 0 0
cpu1 50 0 50 400 0 0 0 0 0 0
";

const STAT_T1: &str = "\
cpu  150 0 150 900 0 0 0 0 0 0
cpu0 80 0 70 450 0 0 0 0 0 0
cpu1 70 0 80 450 0 0 0 0 0 0
";

const STAT_RESET: &str = "\
cpu0 10 0 10 100 0 0 0 0 0 0
cpu1 70 0 80 450 0 0 0 0 0 0
";

const MEMINFO: &str = "\
MemTotal:       16384000 kB
MemFree:         2000000 kB
MemAvailable:    8192000 kB
SwapTotal:       4096000 kB
SwapFree:        3072000 kB
";

const LOADAVG: &str = "0.52 1.05 2.34 1/234 5678\n";

const MOUNTINFO: &str = "\
34 30 8:1 / / rw,relatime - ext4 /dev/sda1 rw,errors=remount-ro
35 34 0:20 / /proc rw,nosuid,nodev,noexec - proc proc rw
36 30 8:2 / /boot rw,relatime - vfat /dev/sda2 rw,fat=0
37 30 8:3 / /data\\040disk rw,relatime - xfs /dev/sdb1 rw
38 30 8:1 / /mnt\\011bind rw,relatime - ext4 /dev/sda1 rw
garbage line without any fields
39 30 0:21 / /run tmpfs - tmpfs tmpfs rw
40 30 8:4 / /home rw,relatime - fuse./mnt/secret rw
";

fn mountinfo_with_n_devices(n: usize) -> String {
    let mut text = String::new();
    for i in 0..n {
        text.push_str(&format!(
            "{id} 30 8:{i} / /mnt{i} rw,relatime - ext4 /dev/sd{i} rw\n",
            id = 100 + i
        ));
    }
    text
}

fn disk(name: &str, total: u64, used: u64) -> DiskReading<'_> {
    DiskReading {
        mount_point: name,
        usage: Some(DiskUsage { total, used }),
    }
}

#[test]
fn parses_proc_stat_ignoring_aggregate_cpu() {
    let cpus = parse_proc_stat(STAT_T0);
    assert_eq!(cpus.len(), 2);
    let c0 = cpus[0].expect("cpu0 present");
    assert_eq!(c0.busy, 100);
    assert_eq!(c0.total, 500);
}

#[test]
fn first_sample_cpu_is_missing_and_second_computes_shares() {
    let c0 = parse_proc_stat(STAT_T0);
    let c1 = parse_proc_stat(STAT_T1);
    assert_eq!(compute_cpu_shares(&[], &c0), (None, false));
    let (shares, truncated) = compute_cpu_shares(&c0, &c1);
    assert!(!truncated);
    // Each core: d_busy = 50, d_total = 100 -> 5000 bp (50.00%).
    assert_eq!(shares, Some(vec![Some(5000), Some(5000)]));
}

#[test]
fn negative_or_zero_delta_marks_cpu_missing() {
    let prev = parse_proc_stat(STAT_T1);
    let reset = parse_proc_stat(STAT_RESET);
    assert_eq!(compute_cpu_shares(&prev, &reset), (None, false));
}

#[test]
fn parses_meminfo_and_loadavg() {
    let (mem, swap) = parse_proc_meminfo(MEMINFO);
    let mem = mem.expect("mem present");
    assert_eq!(mem.total(), 16_384_000 * 1024);
    assert_eq!(mem.available(), 8_192_000 * 1024);
    assert_eq!(mem.used(), 8_192_000 * 1024);
    let swap = swap.expect("swap present");
    assert_eq!(swap.total(), 4_096_000 * 1024);
    assert_eq!(swap.used(), 1_024_000 * 1024);

    let load = parse_proc_loadavg(LOADAVG).expect("load present");
    assert_eq!(load.one(), 52);
    assert_eq!(load.five(), 105);
    assert_eq!(load.fifteen(), 234);
}

#[test]
fn parses_missing_meminfo_as_none() {
    let (mem, swap) = parse_proc_meminfo("MemTotal: 1024 kB\n");
    assert!(mem.is_none());
    assert!(swap.is_none());
}

#[test]
fn runner_init_tick_and_summary_from_state() {
    let mut runner = RunnerLogic::new();
    runner
        .init(
            1_700_000_000_000,
            1_000,
            ProcReadings {
                stat: Some(STAT_T0),
                meminfo: Some(MEMINFO),
                loadavg: Some(LOADAVG),
                ..ProcReadings::default()
            },
        )
        .expect("init");
    let first = summary_from_state(&runner.state()).expect("summary");
    assert_eq!(first.cpu_bp, None);
    assert_eq!(first.mem_bp, Some(5000));

    runner
        .tick(
            1_700_000_005_000,
            6_000,
            ProcReadings {
                stat: Some(STAT_T1),
                meminfo: Some(MEMINFO),
                loadavg: Some(LOADAVG),
                ..ProcReadings::default()
            },
        )
        .expect("tick");
    let second = summary_from_state(&runner.state()).expect("summary");
    assert_eq!(second.cpu_bp, Some(5000));
    assert_eq!(second.mem_bp, Some(5000));
    assert_eq!(runner.history().expect("history").samples().len(), 2);
}

#[test]
fn mountinfo_includes_only_first_mount_point_per_block_device_mx_50_mx_51() {
    assert_eq!(
        parse_proc_mountinfo(MOUNTINFO),
        vec!["/".to_owned(), "/boot".to_owned(), "/data disk".to_owned()]
    );
    assert_eq!(
        parse_proc_mountinfo("1 2 3:4 / /only rw - ext4 /dev/x rw\n"),
        vec!["/only".to_owned()]
    );
}

#[test]
fn snap_images_are_skipped_and_a_zfs_pool_is_one_entry_mx_54_mx_55() {
    let text = "\
1 0 0:1 / / rw - zfs rpool/ROOT/os rw
2 1 7:1 / /snap/core ro - squashfs /dev/loop1 ro
3 1 0:2 / /home rw - zfs rpool/home rw
4 1 0:2 /me /mnt/bind rw - zfs rpool/home rw
5 1 0:3 / /boot rw - zfs bpool/BOOT rw
6 1 8:1 / /data rw - ext4 /dev/sda1 rw
";
    let groups: Vec<(String, Vec<String>)> = parse_disk_groups(text)
        .into_iter()
        .map(|group| (group.mount_point, group.members))
        .collect();
    let entry = |name: &str, members: &[&str]| {
        let members = members.iter().map(|member| (*member).to_owned()).collect();
        (name.to_owned(), members)
    };
    assert_eq!(
        groups,
        vec![
            entry("/", &["/", "/home"]),
            entry("/boot", &["/boot"]),
            entry("/data", &["/data"]),
        ]
    );
}

#[test]
fn zfs_snapshots_and_covered_mounts_are_not_included_mx_55_mx_56() {
    let text = "\
1 0 0:1 / / rw - zfs rpool/os rw
2 1 0:9 / /.zfs/snapshot/daily ro - zfs rpool/os@daily ro
3 1 0:5 / /boot rw - autofs systemd-1 rw
4 3 8:1 / /boot rw - vfat /dev/sda1 rw
5 1 8:2 / /data rw - ext4 /dev/sda2 rw
6 5 0:7 / /data rw - tmpfs tmpfs rw
";
    let groups: Vec<_> = parse_disk_groups(text)
        .into_iter()
        .map(|group| (group.mount_point, group.members.len()))
        .collect();
    assert_eq!(groups, vec![("/".to_owned(), 1), ("/boot".to_owned(), 1)]);
}

#[test]
fn pool_reads_at_most_the_bounded_number_of_datasets_mx_55() {
    let text: String = (0..MAX_POOL_DATASETS + 5)
        .map(|index| format!("1 0 0:1 / /d{index} rw - zfs pool/d{index} rw\n"))
        .collect();
    let groups = parse_disk_groups(&text);
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].members.len(), MAX_POOL_DATASETS);
}

#[test]
fn pool_usage_adds_used_and_counts_shared_free_once_mx_55() {
    let usage = |total, used| Some(DiskUsage { total, used });
    assert_eq!(
        combine_usage(&[usage(100, 40), usage(860, 800)]),
        usage(900, 840)
    );
    assert_eq!(combine_usage(&[usage(100, 40)]), usage(100, 40));
    assert_eq!(combine_usage(&[usage(100, 40), None]), None);
    assert_eq!(combine_usage(&[]), None);
}

#[test]
fn over_bound_mount_path_is_skipped_and_keeps_other_metrics_mx_52() {
    let long = "p".repeat(MX_MAX_MOUNT_PATH_BYTES);
    let text =
        format!("1 2 3:4 / /{long} rw - ext4 /dev/a rw\n1 2 3:4 / /short rw - ext4 /dev/a rw\n");
    assert_eq!(parse_proc_mountinfo(&text), vec!["/short".to_owned()]);
    let only_long = format!("1 2 3:4 / /{long} rw - ext4 /dev/a rw\n");
    let mut runner = RunnerLogic::new();
    runner
        .init(
            1,
            1,
            ProcReadings {
                mountinfo: Some(&only_long),
                loadavg: Some("0.50 0.25 0.10 1/2 3"),
                ..ProcReadings::default()
            },
        )
        .expect("an over-bound mount path never fails the sample");
    let history = runner.history().expect("history");
    assert!(history.mounts().is_empty());
    assert!(history.samples()[0].load().is_some());
}

#[test]
fn runner_init_collects_mounts_and_disks_mx_9_mx_26() {
    let mut runner = RunnerLogic::new();
    let disks = [disk("/", 1000, 400), disk("/data disk", 2000, 500)];
    runner
        .init(
            1_700_000_000_000,
            1_000,
            ProcReadings {
                stat: Some(STAT_T0),
                meminfo: Some(MEMINFO),
                loadavg: Some(LOADAVG),
                mountinfo: Some(MOUNTINFO),
                disks: &disks,
            },
        )
        .expect("init");
    let history = runner.history().expect("history");
    assert_eq!(
        history.mounts(),
        ["/".to_owned(), "/boot".into(), "/data disk".into()].as_slice()
    );
    let sample = &history.samples()[0];
    assert!(sample.cpu().is_none());
    assert_eq!(sample.disks().len(), 3);
    assert_eq!(sample.disks()[0].expect("root disk").used(), 400);
    assert!(sample.disks()[1].is_none());
    assert_eq!(sample.disks()[2].expect("data disk").used(), 500);
    assert!(!sample.disks_truncated());
}

#[test]
fn runner_tick_updates_disks_and_keeps_missing_as_none_mx_22() {
    let mut runner = RunnerLogic::new();
    let init_disks = [disk("/", 1000, 400)];
    runner
        .init(
            1_700_000_000_000,
            1_000,
            ProcReadings {
                stat: Some(STAT_T0),
                meminfo: Some(MEMINFO),
                loadavg: Some(LOADAVG),
                mountinfo: Some(MOUNTINFO),
                disks: &init_disks,
            },
        )
        .expect("init");
    let tick_disks = [disk("/", 1000, 600), disk("/data disk", 2000, 500)];
    runner
        .tick(
            1_700_000_005_000,
            6_000,
            ProcReadings {
                stat: Some(STAT_T1),
                meminfo: Some(MEMINFO),
                loadavg: Some(LOADAVG),
                mountinfo: Some("garbage\n"),
                disks: &tick_disks,
            },
        )
        .expect("tick");
    let history = runner.history().expect("history");
    let sample = history.samples().last().expect("latest sample");
    assert_eq!(sample.disks().len(), 3);
    assert_eq!(sample.disks()[0].expect("root disk").used(), 600);
    assert!(sample.disks()[1].is_none());
    assert_eq!(sample.disks()[2].expect("data disk").used(), 500);
}

#[test]
fn runner_mountinfo_unavailable_keeps_history_mounts_with_missing_disks_mx_22() {
    let mut runner = RunnerLogic::new();
    let init_disks = [disk("/", 1000, 400)];
    runner
        .init(
            1_700_000_000_000,
            1_000,
            ProcReadings {
                mountinfo: Some(MOUNTINFO),
                disks: &init_disks,
                ..ProcReadings::default()
            },
        )
        .expect("init");
    runner
        .tick(
            1_700_000_005_000,
            6_000,
            ProcReadings {
                mountinfo: None,
                disks: &[],
                ..ProcReadings::default()
            },
        )
        .expect("tick");
    let history = runner.history().expect("history");
    assert_eq!(history.mounts().len(), 3);
    let sample = history.samples().last().expect("latest sample");
    assert_eq!(sample.disks().len(), 3);
    assert!(sample.disks().iter().all(Option::is_none));
}

#[test]
fn runner_new_mount_appended_via_new_mounts_patch_mxe_15() {
    let mut runner = RunnerLogic::new();
    let one = "100 30 8:1 / / rw - ext4 /dev/sda1 rw\n";
    runner
        .init(
            1_700_000_000_000,
            1_000,
            ProcReadings {
                mountinfo: Some(one),
                disks: &[disk("/", 1000, 400)],
                ..ProcReadings::default()
            },
        )
        .expect("init");
    let two = "100 30 8:1 / / rw - ext4 /dev/sda1 rw\n101 30 8:2 / /data rw - xfs /dev/sdb1 rw\n";
    runner
        .tick(
            1_700_000_005_000,
            6_000,
            ProcReadings {
                mountinfo: Some(two),
                disks: &[disk("/", 1000, 450), disk("/data", 2000, 100)],
                ..ProcReadings::default()
            },
        )
        .expect("tick");
    let history = runner.history().expect("history");
    assert_eq!(
        history.mounts(),
        ["/".to_owned(), "/data".into()].as_slice()
    );
    let sample = history.samples().last().expect("latest sample");
    assert_eq!(sample.disks().len(), 2);
    assert_eq!(sample.disks()[1].expect("data disk").used(), 100);
}

#[test]
fn runner_init_over_mount_cap_truncates_and_keeps_first_cap_mx_26() {
    let mountinfo = mountinfo_with_n_devices(20);
    let mut runner = RunnerLogic::new();
    runner
        .init(
            1_700_000_000_000,
            1_000,
            ProcReadings {
                mountinfo: Some(&mountinfo),
                disks: &[],
                ..ProcReadings::default()
            },
        )
        .expect("init");
    let history = runner.history().expect("history");
    assert_eq!(history.mounts().len(), lattice_metrics::MX_MAX_MOUNTS);
    assert_eq!(history.mounts()[0], "/mnt0");
    assert_eq!(history.mounts()[15], "/mnt15");
    let sample = &history.samples()[0];
    assert!(sample.disks_truncated());
    assert_eq!(sample.disks().len(), lattice_metrics::MX_MAX_MOUNTS);
    assert!(sample.disks().iter().all(Option::is_none));
}

#[test]
fn runner_new_mount_after_mount_cap_is_skipped_and_truncated_mxe_15() {
    let mountinfo = mountinfo_with_n_devices(16);
    let mut runner = RunnerLogic::new();
    runner
        .init(
            1_700_000_000_000,
            1_000,
            ProcReadings {
                mountinfo: Some(&mountinfo),
                disks: &[],
                ..ProcReadings::default()
            },
        )
        .expect("init cap");
    let observed = mountinfo_with_n_devices(17);
    runner
        .tick(
            1_700_000_005_000,
            6_000,
            ProcReadings {
                mountinfo: Some(&observed),
                disks: &[disk("/mnt0", 1000, 100), disk("/mnt16", 1000, 900)],
                ..ProcReadings::default()
            },
        )
        .expect("tick");
    let history = runner.history().expect("history");
    assert_eq!(history.mounts().len(), lattice_metrics::MX_MAX_MOUNTS);
    assert!(!history.mounts().iter().any(|m| m == "/mnt16"));
    let sample = history.samples().last().expect("latest sample");
    assert!(sample.disks_truncated());
    assert_eq!(sample.disks().len(), lattice_metrics::MX_MAX_MOUNTS);
    assert_eq!(sample.disks()[0].expect("mnt0 disk").used(), 100);
}

#[test]
fn runner_disappeared_mount_keeps_row_with_missing_disk_mx_22() {
    let mut runner = RunnerLogic::new();
    runner
        .init(
            1_700_000_000_000,
            1_000,
            ProcReadings {
                mountinfo: Some(MOUNTINFO),
                disks: &[],
                ..ProcReadings::default()
            },
        )
        .expect("init");
    let observed = "100 30 8:1 / / rw - ext4 /dev/sda1 rw\n";
    runner
        .tick(
            1_700_000_005_000,
            6_000,
            ProcReadings {
                mountinfo: Some(observed),
                disks: &[disk("/", 1000, 700)],
                ..ProcReadings::default()
            },
        )
        .expect("tick");
    let history = runner.history().expect("history");
    assert_eq!(history.mounts().len(), 3);
    let sample = history.samples().last().expect("latest sample");
    assert_eq!(sample.disks().len(), 3);
    assert_eq!(sample.disks()[0].expect("root disk").used(), 700);
    assert!(sample.disks()[1].is_none());
    assert!(sample.disks()[2].is_none());
}

#[test]
fn runner_invalid_disk_usage_reading_becomes_missing_not_zero_mx_22() {
    let mut runner = RunnerLogic::new();
    runner
        .init(
            1_700_000_000_000,
            1_000,
            ProcReadings {
                mountinfo: Some(MOUNTINFO),
                disks: &[disk("/", 100, 200)],
                ..ProcReadings::default()
            },
        )
        .expect("init");
    let sample = &runner.history().expect("history").samples()[0];
    assert_eq!(sample.disks().len(), 3);
    assert!(sample.disks()[0].is_none());
}

#[test]
fn binary_byte_formatting() {
    assert_eq!(format_bytes_binary(512), "512 B");
    assert_eq!(format_bytes_binary(1024), "1.0 KiB");
    assert_eq!(format_bytes_binary(1536), "1.5 KiB");
    assert_eq!(format_bytes_binary(2 * 1024 * 1024 * 1024), "2.0 GiB");
}

#[test]
fn viewer_renders_missing_as_em_dash_and_live_values() {
    let mut runner = RunnerLogic::new();
    runner
        .init(1_700_000_000_000, 1_000, ProcReadings::default())
        .expect("init");
    let mut viewer = ViewerLogic::new();
    viewer.load(&encode_node(&runner.state())).expect("load");
    let rendered = viewer.tree();
    let texts: Vec<&str> = rendered
        .nodes
        .iter()
        .filter_map(|node| match &node.widget {
            lattice_view_tree::Widget::Text { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert!(texts.contains(&"—"));
    assert!(!texts.contains(&"0.0%"));
}
