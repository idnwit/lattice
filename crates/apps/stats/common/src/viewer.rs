use lattice_metrics::{Disk, History, Load, Sample, Swap, metrics_registry_v1};
use lattice_sync_state::decode_node;
use lattice_view_tree::{Tone, ViewNode, ViewTree, Widget};

use crate::error::StatsError;
use crate::proc_parse::{format_bytes_binary, summary_from_history};

const KEY_ROOT: &str = "stats.root";
const MAX_CPU_ROWS: usize = 64;
const METER_CELLS: usize = 8;
const MISSING: &str = "—";

/// Pure viewer-side renderer for `dev.lattice.stats`.
#[derive(Debug, Default)]
pub struct ViewerLogic {
    history: Option<History>,
}

impl ViewerLogic {
    /// Creates a viewer in the loading state before any snapshot is applied.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Loads committed canonical `metrics_history` v1 state bytes.
    ///
    /// # Errors
    ///
    /// Returns [`StatsError::InvalidState`] when bytes are not a valid canonical node.
    pub fn load(&mut self, bytes: &[u8]) -> Result<(), StatsError> {
        let registry = metrics_registry_v1();
        let node = decode_node(bytes, &registry).map_err(|_| StatsError::InvalidState)?;
        let history = History::from_node(&node).map_err(|_| StatsError::InvalidState)?;
        self.history = Some(history);
        Ok(())
    }

    /// Builds the v0 [`ViewTree`] showing latest CPU, Memory, Swap, Load, and Disk readings.
    ///
    /// Missing readings always render as `—` (never `0`).
    #[must_use]
    pub fn tree(&self) -> ViewTree {
        let mut nodes = vec![node(KEY_ROOT, None, Widget::Column { gap: 1, grow: true })];
        nodes.push(text_node(
            "stats.title",
            KEY_ROOT,
            "Worker stats",
            Tone::Default,
        ));
        let Some(history) = &self.history else {
            nodes.push(text_node(
                "stats.status",
                KEY_ROOT,
                "Loading metrics…",
                Tone::Muted,
            ));
            return finish_tree(nodes);
        };
        let Some(sample) = history.samples().last() else {
            nodes.push(text_node(
                "stats.status",
                KEY_ROOT,
                "No samples yet",
                Tone::Muted,
            ));
            return finish_tree(nodes);
        };
        let cpu_text = summary_from_history(history)
            .and_then(|s| s.cpu_bp)
            .map_or_else(|| MISSING.to_owned(), format_percent_bp);
        push_kv(&mut nodes, "stats.cpu", "CPU", &cpu_text);
        push_cpu_rows(&mut nodes, sample);
        let mem_text = sample.mem().map_or_else(
            || MISSING.to_owned(),
            |mem| {
                format!(
                    "{} / {}",
                    format_bytes_binary(mem.used()),
                    format_bytes_binary(mem.total())
                )
            },
        );
        push_kv(&mut nodes, "stats.mem", "Memory", &mem_text);
        let swap_text = sample
            .swap()
            .map_or_else(|| MISSING.to_owned(), format_swap);
        push_kv(&mut nodes, "stats.swap", "Swap", &swap_text);
        let load_text = sample
            .load()
            .map_or_else(|| MISSING.to_owned(), format_load);
        push_kv(&mut nodes, "stats.load", "Load", &load_text);
        push_disks(&mut nodes, history, sample);
        finish_tree(nodes)
    }
}

fn push_disks(nodes: &mut Vec<ViewNode>, history: &History, sample: &Sample) {
    nodes.push(text_node("stats.disks", KEY_ROOT, "Disks", Tone::Default));
    push_disk_rows(nodes, history, sample);
    if sample.disks_truncated() {
        nodes.push(text_node(
            "stats.disks.truncated",
            KEY_ROOT,
            "Disk list truncated",
            Tone::Muted,
        ));
    }
}

fn push_disk_rows(nodes: &mut Vec<ViewNode>, history: &History, sample: &Sample) {
    for (index, mount) in history.mounts().iter().enumerate() {
        let key = format!("stats.disk.{index}");
        let disk = sample.disks().get(index).copied().flatten();
        let text = format_disk_row(mount, disk);
        nodes.push(text_node(&key, KEY_ROOT, &text, Tone::Default));
    }
}

fn format_disk_row(mount: &str, disk: Option<Disk>) -> String {
    match disk {
        Some(disk) => format!(
            "{mount} {} / {} [{}] {}",
            format_bytes_binary(disk.used()),
            format_bytes_binary(disk.total()),
            percent_meter(disk),
            percent_text(disk),
        ),
        None => format!("{mount} {MISSING}"),
    }
}

fn percent_whole(disk: Disk) -> u64 {
    if disk.total() == 0 {
        return 0;
    }
    let total = u128::from(disk.total());
    let scaled = (u128::from(disk.used()) * 100 + total / 2) / total;
    u64::try_from(scaled.min(100)).unwrap_or(100)
}

fn percent_text(disk: Disk) -> String {
    match percent_whole_opt(disk) {
        Some(percent) => format!("{percent}%"),
        None => MISSING.to_owned(),
    }
}

fn percent_whole_opt(disk: Disk) -> Option<u64> {
    (disk.total() > 0).then(|| percent_whole(disk))
}

fn percent_meter(disk: Disk) -> String {
    let filled = match percent_whole_opt(disk) {
        Some(percent) => (percent * u64::try_from(METER_CELLS).unwrap_or(0) + 50) / 100,
        None => 0,
    };
    let filled = usize::try_from(filled)
        .unwrap_or(METER_CELLS)
        .min(METER_CELLS);
    let mut meter = String::with_capacity(METER_CELLS * 3);
    for _ in 0..filled {
        meter.push('█');
    }
    for _ in filled..METER_CELLS {
        meter.push('░');
    }
    meter
}

fn push_cpu_rows(nodes: &mut Vec<ViewNode>, sample: &Sample) {
    let Some(cpus) = sample.cpu() else {
        return;
    };
    for (index, share) in cpus.iter().take(MAX_CPU_ROWS).enumerate() {
        let value = share.map_or_else(|| MISSING.to_owned(), format_percent_bp);
        push_kv(
            nodes,
            &format!("stats.cpu.{index}"),
            &format!("cpu{index}"),
            &value,
        );
    }
    if sample.cpu_truncated() || cpus.len() > MAX_CPU_ROWS {
        nodes.push(text_node(
            "stats.cpu.truncated",
            KEY_ROOT,
            "CPU list truncated",
            Tone::Muted,
        ));
    }
}

fn finish_tree(nodes: Vec<ViewNode>) -> ViewTree {
    ViewTree {
        vocabulary_version: 0,
        nodes,
    }
}

fn node(key: &str, parent: Option<&str>, widget: Widget) -> ViewNode {
    ViewNode {
        key: key.to_owned(),
        parent: parent.map(str::to_owned),
        widget,
    }
}

fn text_node(key: &str, parent: &str, text: &str, tone: Tone) -> ViewNode {
    node(
        key,
        Some(parent),
        Widget::Text {
            text: text.to_owned(),
            tone,
        },
    )
}

fn push_kv(nodes: &mut Vec<ViewNode>, key: &str, label: &str, value: &str) {
    nodes.push(node(
        key,
        Some(KEY_ROOT),
        Widget::Row {
            gap: 2,
            grow: false,
        },
    ));
    nodes.push(text_node(&format!("{key}.label"), key, label, Tone::Muted));
    nodes.push(text_node(
        &format!("{key}.value"),
        key,
        value,
        Tone::Default,
    ));
}

fn format_percent_bp(bp: u16) -> String {
    let clamped = bp.min(10_000);
    format!("{}.{}%", clamped / 100, (clamped % 100) / 10)
}

fn format_swap(swap: Swap) -> String {
    format!(
        "{} / {}",
        format_bytes_binary(swap.used()),
        format_bytes_binary(swap.total())
    )
}

fn format_load(load: Load) -> String {
    format!(
        "{}.{:02} / {}.{:02} / {}.{:02}",
        load.one() / 100,
        load.one() % 100,
        load.five() / 100,
        load.five() % 100,
        load.fifteen() / 100,
        load.fifteen() % 100,
    )
}
