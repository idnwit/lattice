use lattice_sync_state::{DomainNode, Node};
use serde::Serialize;

use crate::bounds::{METRICS_DOMAIN_TYPE, METRICS_SCHEMA_VERSION};
use crate::codec::encode_snapshot;
use crate::error::MetricsError;
use crate::validate::{validate_cpu, validate_mounts, validate_sample_disks, validate_samples};

/// Memory reading in bytes from `/proc/meminfo` (`MemTotal`, `MemTotal - MemAvailable`, `MemAvailable`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Mem {
    total: u64,
    used: u64,
    available: u64,
}

impl Mem {
    /// Constructs a validated memory reading.
    ///
    /// # Errors
    ///
    /// [`MetricsError::InvalidMem`] when `used > total` or `available > total`.
    pub const fn try_new(total: u64, used: u64, available: u64) -> Result<Self, MetricsError> {
        if used > total || available > total {
            return Err(MetricsError::InvalidMem);
        }
        Ok(Self {
            total,
            used,
            available,
        })
    }

    /// Total memory in bytes.
    pub const fn total(self) -> u64 {
        self.total
    }

    /// Used memory in bytes.
    pub const fn used(self) -> u64 {
        self.used
    }

    /// Available memory in bytes.
    pub const fn available(self) -> u64 {
        self.available
    }
}

/// Swap reading in bytes from `/proc/meminfo` (`SwapTotal`, `SwapTotal - SwapFree`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Swap {
    total: u64,
    used: u64,
}

impl Swap {
    /// Constructs a validated swap reading.
    ///
    /// # Errors
    ///
    /// [`MetricsError::InvalidSwap`] when `used > total`.
    pub const fn try_new(total: u64, used: u64) -> Result<Self, MetricsError> {
        if used > total {
            return Err(MetricsError::InvalidSwap);
        }
        Ok(Self { total, used })
    }

    /// Total swap in bytes.
    pub const fn total(self) -> u64 {
        self.total
    }

    /// Used swap in bytes.
    pub const fn used(self) -> u64 {
        self.used
    }
}

/// Disk space reading in bytes for one mount (`f_blocks * f_frsize`, `(f_blocks - f_bfree) * f_frsize`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Disk {
    total: u64,
    used: u64,
}

impl Disk {
    /// Constructs a validated disk reading.
    ///
    /// # Errors
    ///
    /// [`MetricsError::InvalidDisk`] when `used > total`.
    pub const fn try_new(total: u64, used: u64) -> Result<Self, MetricsError> {
        if used > total {
            return Err(MetricsError::InvalidDisk);
        }
        Ok(Self { total, used })
    }

    /// Total filesystem bytes.
    pub const fn total(self) -> u64 {
        self.total
    }

    /// Used filesystem bytes.
    pub const fn used(self) -> u64 {
        self.used
    }
}

/// Load average in hundredths from `/proc/loadavg`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Load {
    one: u32,
    five: u32,
    fifteen: u32,
}

impl Load {
    /// Constructs a load-average reading.
    pub const fn try_new(one: u32, five: u32, fifteen: u32) -> Result<Self, MetricsError> {
        Ok(Self { one, five, fifteen })
    }

    /// 1-minute load average in hundredths.
    pub const fn one(self) -> u32 {
        self.one
    }

    /// 5-minute load average in hundredths.
    pub const fn five(self) -> u32 {
        self.five
    }

    /// 15-minute load average in hundredths.
    pub const fn fifteen(self) -> u32 {
        self.fifteen
    }
}

/// One tick's sampled host metrics in exact `16-metrics-encoding.md` field order.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Sample {
    tick: u32,
    cpu: Option<Vec<Option<u16>>>,
    cpu_truncated: bool,
    mem: Option<Mem>,
    swap: Option<Swap>,
    disks: Vec<Option<Disk>>,
    disks_truncated: bool,
    load: Option<Load>,
}

impl Sample {
    /// Constructs and validates one sample against all per-sample rules.
    ///
    /// Cross-field checks against `History::mounts` (`disks.len() <= mounts.len()`
    /// and `disks_truncated => mounts.len() == MX_MAX_MOUNTS`) are enforced by
    /// [`History::try_new`] and [`crate::apply_patch`].
    ///
    /// # Errors
    ///
    /// [`MetricsError`] on any CPU, disk, or truncation invariant violation.
    #[expect(
        clippy::too_many_arguments,
        reason = "the canonical Sample record has eight fields in 16-metrics-encoding layout order"
    )]
    pub fn try_new(
        tick: u32,
        cpu: Option<Vec<Option<u16>>>,
        cpu_truncated: bool,
        mem: Option<Mem>,
        swap: Option<Swap>,
        disks: Vec<Option<Disk>>,
        disks_truncated: bool,
        load: Option<Load>,
    ) -> Result<Self, MetricsError> {
        validate_cpu(cpu.as_deref(), cpu_truncated)?;
        validate_sample_disks(&disks, disks_truncated, None)?;
        Ok(Self {
            tick,
            cpu,
            cpu_truncated,
            mem,
            swap,
            disks,
            disks_truncated,
            load,
        })
    }

    /// Tick index since `History::started_at` (MX-14).
    pub const fn tick(&self) -> u32 {
        self.tick
    }

    /// Per-CPU busy shares in hundredths of a percent (`0..=10000`), or `None` when missing.
    pub fn cpu(&self) -> Option<&[Option<u16>]> {
        self.cpu.as_deref()
    }

    /// Whether logical CPUs beyond `MX_MAX_CPUS` were omitted.
    pub const fn cpu_truncated(&self) -> bool {
        self.cpu_truncated
    }

    /// Memory reading, or `None` when missing.
    pub const fn mem(&self) -> Option<Mem> {
        self.mem
    }

    /// Swap reading, or `None` when missing.
    pub const fn swap(&self) -> Option<Swap> {
        self.swap
    }

    /// Disk readings aligned by index with `History::mounts`.
    pub fn disks(&self) -> &[Option<Disk>] {
        &self.disks
    }

    /// Whether mounts beyond `MX_MAX_MOUNTS` were omitted.
    pub const fn disks_truncated(&self) -> bool {
        self.disks_truncated
    }

    /// Load-average reading, or `None` when missing.
    pub const fn load(&self) -> Option<Load> {
        self.load
    }
}

/// Retained 1-hour metrics history (`metrics_history` v1 snapshot payload).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct History {
    started_at: u64,
    mounts: Vec<String>,
    samples: Vec<Sample>,
}

impl History {
    /// Constructs and validates a complete metrics history against every rule in
    /// `16-metrics-encoding.md`.
    ///
    /// # Errors
    ///
    /// [`MetricsError`] on any validation table failure.
    pub fn try_new(
        started_at: u64,
        mounts: Vec<String>,
        samples: Vec<Sample>,
    ) -> Result<Self, MetricsError> {
        if started_at == 0 {
            return Err(MetricsError::ZeroStartedAt);
        }
        validate_mounts(&mounts)?;
        validate_samples(&samples, mounts.len())?;
        Ok(Self {
            started_at,
            mounts,
            samples,
        })
    }

    /// Worker wall-clock Unix milliseconds when this history incarnation began (MX-15).
    pub const fn started_at(&self) -> u64 {
        self.started_at
    }

    /// Append-only mount-point paths indexed by `Sample::disks`.
    pub fn mounts(&self) -> &[String] {
        &self.mounts
    }

    /// Retained samples, oldest first.
    pub fn samples(&self) -> &[Sample] {
        &self.samples
    }

    /// Wraps this history as a `metrics_history` v1 [`Node::Domain`] root (MXE-1).
    pub fn to_node(&self) -> Node {
        Node::Domain(DomainNode {
            type_name: METRICS_DOMAIN_TYPE.to_owned(),
            version: METRICS_SCHEMA_VERSION,
            payload: encode_snapshot(self),
        })
    }

    /// Decodes and validates a `metrics_history` v1 [`Node::Domain`] root.
    ///
    /// # Errors
    ///
    /// [`MetricsError::UnexpectedNode`] if `node` is not `metrics_history` v1,
    /// or any [`crate::decode_snapshot`] error.
    pub fn from_node(node: &Node) -> Result<Self, MetricsError> {
        let Node::Domain(domain) = node else {
            return Err(MetricsError::UnexpectedNode);
        };
        if domain.type_name != METRICS_DOMAIN_TYPE || domain.version != METRICS_SCHEMA_VERSION {
            return Err(MetricsError::UnexpectedNode);
        }
        crate::codec::decode_snapshot(&domain.payload)
    }
}

/// Incremental domain patch adding new mounts and one sample (`metrics_history` v1).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Patch {
    new_mounts: Vec<String>,
    sample: Sample,
}

impl Patch {
    /// Constructs and validates a patch payload.
    ///
    /// # Errors
    ///
    /// [`MetricsError`] when `new_mounts` exceeds bounds or contains duplicates.
    pub fn try_new(new_mounts: Vec<String>, sample: Sample) -> Result<Self, MetricsError> {
        validate_mounts(&new_mounts)?;
        Ok(Self { new_mounts, sample })
    }

    /// New mount-point paths appended to `History::mounts` before adding `sample`.
    pub fn new_mounts(&self) -> &[String] {
        &self.new_mounts
    }

    /// The newly taken sample to append.
    pub const fn sample(&self) -> &Sample {
        &self.sample
    }
}
