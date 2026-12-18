use std::collections::BTreeSet;

use crate::bounds::{
    MX_HISTORY_TICKS, MX_HISTORY_TICKS_USIZE, MX_MAX_CPU_HUNDREDTHS, MX_MAX_CPUS,
    MX_MAX_MOUNT_PATH_BYTES, MX_MAX_MOUNTS,
};
use crate::error::MetricsError;
use crate::types::{Disk, Sample};

pub(crate) fn validate_mounts(mounts: &[String]) -> Result<(), MetricsError> {
    if mounts.len() > MX_MAX_MOUNTS {
        return Err(MetricsError::Bound { what: "mounts" });
    }
    let mut seen = BTreeSet::new();
    for mount in mounts {
        if mount.len() > MX_MAX_MOUNT_PATH_BYTES {
            return Err(MetricsError::Bound { what: "mount_path" });
        }
        if !seen.insert(mount.as_str()) {
            return Err(MetricsError::DuplicateMount);
        }
    }
    Ok(())
}

pub(crate) fn validate_cpu(
    cpu: Option<&[Option<u16>]>,
    cpu_truncated: bool,
) -> Result<(), MetricsError> {
    if cpu_truncated && !matches!(cpu, Some(entries) if entries.len() == MX_MAX_CPUS) {
        return Err(MetricsError::InvalidCpuTruncation);
    }
    let Some(entries) = cpu else {
        return Ok(());
    };
    if entries.len() > MX_MAX_CPUS {
        return Err(MetricsError::Bound { what: "cpu" });
    }
    let mut has_present = false;
    for value in entries.iter().flatten() {
        if *value > MX_MAX_CPU_HUNDREDTHS {
            return Err(MetricsError::CpuOutOfRange);
        }
        has_present = true;
    }
    if !has_present {
        return Err(MetricsError::EmptyCpuSample);
    }
    Ok(())
}

pub(crate) fn validate_sample_disks(
    disks: &[Option<Disk>],
    disks_truncated: bool,
    mount_count: Option<usize>,
) -> Result<(), MetricsError> {
    if disks.len() > MX_MAX_MOUNTS {
        return Err(MetricsError::Bound { what: "disks" });
    }
    if let Some(mounts_len) = mount_count
        && disks.len() > mounts_len
    {
        return Err(MetricsError::DisksExceedMounts);
    }
    if disks_truncated
        && (disks.len() != MX_MAX_MOUNTS || mount_count.is_some_and(|len| len != MX_MAX_MOUNTS))
    {
        return Err(MetricsError::InvalidDiskTruncation);
    }
    Ok(())
}

pub(crate) fn validate_samples(samples: &[Sample], mounts_len: usize) -> Result<(), MetricsError> {
    if samples.len() > MX_HISTORY_TICKS_USIZE {
        return Err(MetricsError::Bound { what: "samples" });
    }
    let mut prev_tick: Option<u32> = None;
    for sample in samples {
        if let Some(prev) = prev_tick
            && sample.tick() <= prev
        {
            return Err(MetricsError::NonIncreasingTick);
        }
        prev_tick = Some(sample.tick());
        validate_sample_disks(sample.disks(), sample.disks_truncated(), Some(mounts_len))?;
    }
    if let (Some(first), Some(last)) = (samples.first(), samples.last()) {
        let span = last
            .tick()
            .checked_sub(first.tick())
            .ok_or(MetricsError::NonIncreasingTick)?;
        if span >= MX_HISTORY_TICKS {
            return Err(MetricsError::WindowExceeded);
        }
    }
    Ok(())
}
