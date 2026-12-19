use lattice_sync_state::encode_node;

use crate::proc_parse::{
    compute_cpu_shares, format_bytes_binary, parse_proc_loadavg, parse_proc_meminfo,
    parse_proc_stat, summary_from_state,
};
use crate::runner::{ProcReadings, RunnerLogic};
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
            },
        )
        .expect("tick");
    let second = summary_from_state(&runner.state()).expect("summary");
    assert_eq!(second.cpu_bp, Some(5000));
    assert_eq!(second.mem_bp, Some(5000));
    assert_eq!(runner.history().expect("history").samples().len(), 2);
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
