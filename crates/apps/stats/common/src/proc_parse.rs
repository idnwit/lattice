use lattice_metrics::{History, Load, MX_MAX_CPU_HUNDREDTHS, MX_MAX_CPUS, Mem, Swap};
use lattice_sync_state::Node;

const KIB_BYTES: u64 = 1024;
const BASIS_POINTS: u128 = MX_MAX_CPU_HUNDREDTHS as u128;

/// Cumulative jiffy counters for one logical CPU from `/proc/stat`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CpuCounters {
    /// `user + nice + system + irq + softirq + steal` (MX-3).
    pub busy: u64,
    /// `busy + idle + iowait` (MX-3).
    pub total: u64,
}

/// Compact summary extracted from the latest confirmed `metrics_history` sample.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StatsSummary {
    /// Mean CPU busy share across present logical CPUs in `0..=10000`.
    pub cpu_bp: Option<u16>,
    /// Memory used share (`used / total`) in `0..=10000`.
    pub mem_bp: Option<u16>,
    /// Latest memory used bytes.
    pub mem_used: Option<u64>,
    /// Latest memory total bytes.
    pub mem_total: Option<u64>,
}

/// Parses per-core `cpuN` lines from `/proc/stat` into a vector indexed by `N` (MX-2, MX-3).
///
/// The aggregate `cpu ` line is ignored. Gaps in numbering become `None`.
#[must_use]
pub fn parse_proc_stat(text: &str) -> Vec<Option<CpuCounters>> {
    let mut out: Vec<Option<CpuCounters>> = Vec::new();
    for line in text.lines() {
        let mut parts = line.split_whitespace();
        let Some(index) = parts.next().and_then(parse_cpu_index) else {
            continue;
        };
        let Some(counters) = parse_cpu_fields(parts) else {
            continue;
        };
        if index >= out.len() {
            out.resize(index + 1, None);
        }
        out[index] = Some(counters);
    }
    out
}

fn parse_cpu_index(label: &str) -> Option<usize> {
    let index_str = label.strip_prefix("cpu")?;
    if index_str.is_empty() || !index_str.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let index = index_str.parse::<usize>().ok()?;
    (index < MX_MAX_CPUS.saturating_mul(2)).then_some(index)
}

fn parse_cpu_fields<'a>(mut parts: impl Iterator<Item = &'a str>) -> Option<CpuCounters> {
    let user = parts.next()?.parse::<u64>().ok()?;
    let nice = parts.next()?.parse::<u64>().ok()?;
    let system = parts.next()?.parse::<u64>().ok()?;
    let idle = parts.next()?.parse::<u64>().ok()?;
    let iowait = parts
        .next()
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(0);
    let irq = parts
        .next()
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(0);
    let softirq = parts
        .next()
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(0);
    let steal = parts
        .next()
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(0);
    let busy = user
        .checked_add(nice)?
        .checked_add(system)?
        .checked_add(irq)?
        .checked_add(softirq)?
        .checked_add(steal)?;
    let total = busy.checked_add(idle)?.checked_add(iowait)?;
    Some(CpuCounters { busy, total })
}

/// Computes per-CPU busy shares in hundredths of a percent (`0..=10000`) per MX-4..MX-7, MX-26, MXE-14.
///
/// Returns `(cpu, cpu_truncated)`. When `prev` is empty or every CPU value is missing,
/// returns `(None, false)` so `cpu_truncated` never violates the encoding invariant.
#[must_use]
pub fn compute_cpu_shares(
    prev: &[Option<CpuCounters>],
    curr: &[Option<CpuCounters>],
) -> (Option<Vec<Option<u16>>>, bool) {
    if prev.is_empty() || curr.is_empty() {
        return (None, false);
    }
    let truncated = curr.len() > MX_MAX_CPUS;
    let count = curr.len().min(MX_MAX_CPUS);
    let mut shares = Vec::with_capacity(count);
    let mut any_present = false;
    for (index, curr_cpu) in curr.iter().enumerate().take(count) {
        let share = match (prev.get(index).copied().flatten(), *curr_cpu) {
            (Some(p), Some(c)) => cpu_share(p, c),
            _ => None,
        };
        if share.is_some() {
            any_present = true;
        }
        shares.push(share);
    }
    if !any_present {
        return (None, false);
    }
    (Some(shares), truncated)
}

fn cpu_share(prev: CpuCounters, curr: CpuCounters) -> Option<u16> {
    if curr.busy < prev.busy || curr.total < prev.total {
        return None;
    }
    let d_busy = curr.busy - prev.busy;
    let d_total = curr.total - prev.total;
    if d_total == 0 {
        return None;
    }
    rounded_bp(d_busy, d_total)
}

fn rounded_bp(part: u64, total: u64) -> Option<u16> {
    if total == 0 {
        return None;
    }
    let total_u = u128::from(total);
    let scaled = (u128::from(part) * BASIS_POINTS + total_u / 2) / total_u;
    let clamped = scaled.min(BASIS_POINTS);
    u16::try_from(clamped).ok()
}

/// Parses `/proc/meminfo` into optional [`Mem`] and [`Swap`] readings in bytes (MX-8).
#[must_use]
pub fn parse_proc_meminfo(text: &str) -> (Option<Mem>, Option<Swap>) {
    let mut mem_total = None;
    let mut mem_available = None;
    let mut swap_total = None;
    let mut swap_free = None;
    for line in text.lines() {
        let Some((key, rest)) = line.split_once(':') else {
            continue;
        };
        let value = rest
            .split_whitespace()
            .next()
            .and_then(|s| s.parse::<u64>().ok())
            .and_then(|kib| kib.checked_mul(KIB_BYTES));
        match key.trim() {
            "MemTotal" => mem_total = value,
            "MemAvailable" => mem_available = value,
            "SwapTotal" => swap_total = value,
            "SwapFree" => swap_free = value,
            _ => {}
        }
    }
    let mem = match (mem_total, mem_available) {
        (Some(total), Some(available)) => total
            .checked_sub(available)
            .and_then(|used| Mem::try_new(total, used, available).ok()),
        _ => None,
    };
    let swap = match (swap_total, swap_free) {
        (Some(total), Some(free)) => total
            .checked_sub(free)
            .and_then(|used| Swap::try_new(total, used).ok()),
        _ => None,
    };
    (mem, swap)
}

/// Parses the first three fields of `/proc/loadavg` into hundredths.
#[must_use]
pub fn parse_proc_loadavg(text: &str) -> Option<Load> {
    let mut parts = text.split_whitespace();
    let one = parse_hundredths(parts.next()?)?;
    let five = parse_hundredths(parts.next()?)?;
    let fifteen = parse_hundredths(parts.next()?)?;
    Load::try_new(one, five, fifteen).ok()
}

fn parse_hundredths(raw: &str) -> Option<u32> {
    let (whole_str, frac_str) = match raw.split_once('.') {
        Some((w, f)) => (w, f),
        None => (raw, ""),
    };
    let whole = whole_str.parse::<u32>().ok()?;
    let bytes = frac_str.as_bytes();
    let digit = |i: usize| -> Option<u32> {
        match bytes.get(i) {
            Some(b) if b.is_ascii_digit() => Some(u32::from(b - b'0')),
            Some(_) => None,
            None => Some(0),
        }
    };
    let tens = digit(0)?;
    let ones = digit(1)?;
    let round = digit(2).unwrap_or(0) >= 5;
    let frac = tens * 10 + ones + u32::from(round);
    whole.checked_mul(100)?.checked_add(frac)
}

/// Raw per-mount filesystem usage in bytes (`statvfs` aggregate, FS-69).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DiskUsage {
    /// Filesystem size in bytes.
    pub total: u64,
    /// Used bytes of the filesystem.
    pub used: u64,
}

/// Extracts the latest compact summary from a validated [`History`].
pub(crate) fn summary_from_history(history: &History) -> Option<StatsSummary> {
    let sample = history.samples().last()?;
    let cpu_bp = sample.cpu().and_then(|cpus| {
        let mut sum: u128 = 0;
        let mut count: u128 = 0;
        for value in cpus.iter().flatten() {
            sum += u128::from(*value);
            count += 1;
        }
        if count == 0 {
            return None;
        }
        let avg = ((sum + count / 2) / count).min(BASIS_POINTS);
        u16::try_from(avg).ok()
    });
    let (mem_bp, mem_used, mem_total) = match sample.mem() {
        Some(mem) => (
            rounded_bp(mem.used(), mem.total()),
            Some(mem.used()),
            Some(mem.total()),
        ),
        None => (None, None, None),
    };
    Some(StatsSummary {
        cpu_bp,
        mem_bp,
        mem_used,
        mem_total,
    })
}

/// Extracts the latest compact summary from a `metrics_history` v1 [`Node`].
#[must_use]
pub fn summary_from_state(node: &Node) -> Option<StatsSummary> {
    let history = History::from_node(node).ok()?;
    summary_from_history(&history)
}

/// Formats a byte count using binary units (`B`, `KiB`, `MiB`, `GiB`, `TiB`) per WSTAT-21.
#[must_use]
pub fn format_bytes_binary(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    if bytes < KIB_BYTES {
        return format!("{bytes} B");
    }
    let mut unit_idx = 0usize;
    let mut divisor = 1u64;
    while unit_idx + 1 < UNITS.len() && bytes / divisor >= KIB_BYTES {
        divisor *= KIB_BYTES;
        unit_idx += 1;
    }
    let whole = bytes / divisor;
    let rem = bytes % divisor;
    let tenth = (u128::from(rem) * 10 + u128::from(divisor) / 2) / u128::from(divisor);
    if tenth >= 10 {
        format!("{}.0 {}", whole + 1, UNITS[unit_idx])
    } else {
        format!("{whole}.{tenth} {}", UNITS[unit_idx])
    }
}
