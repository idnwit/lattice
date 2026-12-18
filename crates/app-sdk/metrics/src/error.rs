use thiserror::Error;

/// Validation, canonical-encoding, and patch-apply errors for `metrics_history`.
///
/// Every variant represents invalid state or wire corruption at a sync domain
/// boundary and carries no raw peer payload bytes.
#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
pub enum MetricsError {
    /// Bytes are malformed, trailing, or non-canonical postcard.
    #[error("encoding is not canonical postcard")]
    Decode,
    /// A byte or entry count bound is violated.
    #[error("bound violated: {what}")]
    Bound {
        /// Stable machine-readable bound name.
        what: &'static str,
    },
    /// History `started_at` is zero.
    #[error("started_at must be nonzero")]
    ZeroStartedAt,
    /// Mount table contains duplicate mount-point paths.
    #[error("duplicate mount path")]
    DuplicateMount,
    /// Sample ticks are not strictly increasing.
    #[error("sample ticks must be strictly increasing")]
    NonIncreasingTick,
    /// Retained sample tick window is at least `MX_HISTORY_TICKS`.
    #[error("sample tick window exceeds MX_HISTORY_TICKS")]
    WindowExceeded,
    /// CPU value exceeds 10000 hundredths of a percent.
    #[error("cpu value exceeds 10000")]
    CpuOutOfRange,
    /// CPU `Some` contains no present reading (MXE-14).
    #[error("cpu Some must contain at least one present value")]
    EmptyCpuSample,
    /// `cpu_truncated` is set without `Some` of `MX_MAX_CPUS` entries.
    #[error("cpu_truncated requires cpu to be Some with MX_MAX_CPUS entries")]
    InvalidCpuTruncation,
    /// `disks_truncated` is set without `MX_MAX_MOUNTS` mounts and disks.
    #[error("disks_truncated requires MX_MAX_MOUNTS mounts and disks")]
    InvalidDiskTruncation,
    /// Memory `used` or `available` exceeds `total`.
    #[error("memory used or available exceeds total")]
    InvalidMem,
    /// Swap `used` exceeds `total`.
    #[error("swap used exceeds total")]
    InvalidSwap,
    /// Disk `used` exceeds `total`.
    #[error("disk used exceeds total")]
    InvalidDisk,
    /// Sample `disks` length exceeds `mounts` length.
    #[error("sample disks length exceeds mounts length")]
    DisksExceedMounts,
    /// Sync node is not a `metrics_history` v1 domain node.
    #[error("unexpected domain node type or version")]
    UnexpectedNode,
}

impl MetricsError {
    /// Stable machine-readable error code for logs and cross-crate reporting.
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Decode => "metrics.decode",
            Self::Bound { .. } => "metrics.bound",
            Self::ZeroStartedAt => "metrics.zero_started_at",
            Self::DuplicateMount => "metrics.duplicate_mount",
            Self::NonIncreasingTick => "metrics.non_increasing_tick",
            Self::WindowExceeded => "metrics.window_exceeded",
            Self::CpuOutOfRange => "metrics.cpu_out_of_range",
            Self::EmptyCpuSample => "metrics.empty_cpu_sample",
            Self::InvalidCpuTruncation => "metrics.invalid_cpu_truncation",
            Self::InvalidDiskTruncation => "metrics.invalid_disk_truncation",
            Self::InvalidMem => "metrics.invalid_mem",
            Self::InvalidSwap => "metrics.invalid_swap",
            Self::InvalidDisk => "metrics.invalid_disk",
            Self::DisksExceedMounts => "metrics.disks_exceed_mounts",
            Self::UnexpectedNode => "metrics.unexpected_node",
        }
    }
}
