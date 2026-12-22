use std::collections::BTreeMap;

use lattice_metrics::MX_MAX_MOUNT_PATH_BYTES;

use crate::proc_parse::DiskUsage;

/// Most mounted datasets summed into one ZFS pool entry (MX-55).
pub(crate) const MAX_POOL_DATASETS: usize = 64;

/// One disk entry and the mounted filesystems its usage is read from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiskGroup {
    /// Mount point that names the entry (MX-9, MX-12).
    pub mount_point: String,
    /// Mount points to read: one for a block device, one per mounted dataset
    /// for a ZFS pool.
    pub members: Vec<String>,
}

/// One included `/proc/self/mountinfo` line.
struct MountLine<'a> {
    mount: String,
    /// Block device path, or ZFS pool name.
    device: &'a str,
    /// Full mount source, which names one dataset inside a pool.
    source: &'a str,
}

/// Parses `/proc/self/mountinfo` into disk entries (MX-9..MX-13,
/// MX-50..MX-52, MX-54..MX-56).
///
/// Mount point is field 5 before the ` - ` separator; after the separator
/// field 1 is the filesystem type and field 2 the mount source. Malformed
/// lines are skipped.
#[must_use]
pub fn parse_disk_groups(text: &str) -> Vec<DiskGroup> {
    let mut sources: Vec<&str> = Vec::new();
    // `None` marks a device whose naming mount point another device holds.
    let mut groups: Vec<(&str, Option<DiskGroup>)> = Vec::new();
    // MX-56: the last mount on a mount point is the one its path reaches.
    let top: BTreeMap<&str, usize> = text
        .lines()
        .enumerate()
        .filter_map(|(index, line)| Some((raw_mount_point(line)?, index)))
        .collect();
    let reachable = text.lines().enumerate().filter(|(index, line)| {
        raw_mount_point(line).and_then(|point| top.get(point)) == Some(index)
    });
    for line in reachable.filter_map(|(_, line)| parse_line(line)) {
        // MX-52: an over-bound path cannot name a mount in the history.
        if line.mount.len() > MX_MAX_MOUNT_PATH_BYTES || sources.contains(&line.source) {
            continue;
        }
        sources.push(line.source);
        if let Some((_, group)) = groups.iter_mut().find(|(key, _)| *key == line.device) {
            if let Some(group) = group
                && group.members.len() < MAX_POOL_DATASETS
            {
                group.members.push(line.mount);
            }
            continue;
        }
        let named = groups
            .iter()
            .filter_map(|(_, group)| group.as_ref())
            .any(|group| group.mount_point == line.mount);
        let group = (!named).then(|| DiskGroup {
            mount_point: line.mount.clone(),
            members: vec![line.mount],
        });
        groups.push((line.device, group));
    }
    groups.into_iter().filter_map(|(_, group)| group).collect()
}

/// Mount points naming the disk entries of [`parse_disk_groups`].
#[must_use]
pub fn parse_proc_mountinfo(text: &str) -> Vec<String> {
    parse_disk_groups(text)
        .into_iter()
        .map(|group| group.mount_point)
        .collect()
}

/// Combines the member readings of one entry (MX-55).
///
/// Datasets of one pool share its free space, so used bytes add up while the
/// free bytes count once. A missing member makes the entry missing: a partial
/// sum would understate the pool.
#[must_use]
pub fn combine_usage(members: &[Option<DiskUsage>]) -> Option<DiskUsage> {
    let mut used: u64 = 0;
    let mut free: u64 = 0;
    for member in members {
        let member = (*member)?;
        used = used.checked_add(member.used)?;
        free = free.max(member.total.checked_sub(member.used)?);
    }
    (!members.is_empty()).then_some(DiskUsage {
        total: used.checked_add(free)?,
        used,
    })
}

fn raw_mount_point(line: &str) -> Option<&str> {
    line.split_whitespace().nth(4)
}

fn parse_line(line: &str) -> Option<MountLine<'_>> {
    let (before, after) = line.split_once(" - ")?;
    let raw_point = raw_mount_point(before)?;
    let mut after_fields = after.split_whitespace();
    let kind = after_fields.next()?;
    let source = after_fields.next()?;
    let device = match kind {
        // MX-54: a read-only image is always full.
        "squashfs" => return None,
        // A snapshot shares its blocks with the dataset it was taken from.
        "zfs" if source.contains('@') => return None,
        "zfs" => source.split('/').next()?,
        _ if source.starts_with("/dev/") => source,
        _ => return None,
    };
    Some(MountLine {
        mount: decode_mountinfo_escapes(raw_point),
        device,
        source,
    })
}

fn decode_mountinfo_escapes(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            out.push(ch);
            continue;
        }
        let mut digits = String::new();
        while digits.len() < 3 {
            match chars.peek() {
                Some(digit) if digit.is_ascii_digit() => {
                    digits.push(*digit);
                    chars.next();
                }
                _ => break,
            }
        }
        match digits.as_str() {
            "040" => out.push(' '),
            "011" => out.push('\t'),
            "012" => out.push('\n'),
            "134" => out.push('\\'),
            _ => {
                out.push('\\');
                out.push_str(&digits);
            }
        }
    }
    out
}
