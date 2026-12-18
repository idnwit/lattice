use std::fmt;
use std::marker::PhantomData;

use serde::de::{self, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};

use crate::bounds::{
    MX_HISTORY_TICKS_USIZE, MX_MAX_CPUS, MX_MAX_MOUNT_PATH_BYTES, MX_MAX_MOUNTS,
    VERIFIED_MAX_SNAPSHOT_BYTES,
};
use crate::error::MetricsError;
use crate::types::{Disk, History, Load, Mem, Patch, Sample, Swap};

struct BoundedString<const LIMIT: usize>(String);

struct BoundedStringVisitor<const LIMIT: usize>;

impl<const LIMIT: usize> Visitor<'_> for BoundedStringVisitor<LIMIT> {
    type Value = BoundedString<LIMIT>;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "a UTF-8 string of at most {LIMIT} bytes")
    }

    fn visit_str<E: de::Error>(self, value: &str) -> Result<Self::Value, E> {
        if value.len() > LIMIT {
            return Err(E::custom("string exceeds metrics bound"));
        }
        Ok(BoundedString(value.to_owned()))
    }

    fn visit_string<E: de::Error>(self, value: String) -> Result<Self::Value, E> {
        if value.len() > LIMIT {
            return Err(E::custom("string exceeds metrics bound"));
        }
        Ok(BoundedString(value))
    }
}

impl<'de, const LIMIT: usize> Deserialize<'de> for BoundedString<LIMIT> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_str(BoundedStringVisitor)
    }
}

struct BoundedVec<T, const LIMIT: usize>(Vec<T>);

struct BoundedSeqVisitor<T, const LIMIT: usize> {
    marker: PhantomData<T>,
}

impl<'de, T, const LIMIT: usize> Visitor<'de> for BoundedSeqVisitor<T, LIMIT>
where
    T: Deserialize<'de>,
{
    type Value = BoundedVec<T, LIMIT>;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "a sequence of at most {LIMIT} items")
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
        let hint = seq.size_hint();
        if hint.is_some_and(|len| len > LIMIT) {
            return Err(de::Error::custom("sequence length exceeds metrics bound"));
        }
        let mut out = Vec::with_capacity(hint.unwrap_or(0).min(LIMIT));
        while let Some(item) = seq.next_element()? {
            if out.len() >= LIMIT {
                return Err(de::Error::custom("sequence length exceeds metrics bound"));
            }
            out.push(item);
        }
        Ok(BoundedVec(out))
    }
}

impl<'de, T, const LIMIT: usize> Deserialize<'de> for BoundedVec<T, LIMIT>
where
    T: Deserialize<'de>,
{
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_seq(BoundedSeqVisitor {
            marker: PhantomData,
        })
    }
}

#[derive(Deserialize)]
struct RawMem {
    total: u64,
    used: u64,
    available: u64,
}

#[derive(Deserialize)]
struct RawSwap {
    total: u64,
    used: u64,
}

#[derive(Deserialize)]
struct RawDisk {
    total: u64,
    used: u64,
}

#[derive(Deserialize)]
struct RawLoad {
    one: u32,
    five: u32,
    fifteen: u32,
}

#[derive(Deserialize)]
struct RawSample {
    tick: u32,
    cpu: Option<BoundedVec<Option<u16>, MX_MAX_CPUS>>,
    cpu_truncated: bool,
    mem: Option<RawMem>,
    swap: Option<RawSwap>,
    disks: BoundedVec<Option<RawDisk>, MX_MAX_MOUNTS>,
    disks_truncated: bool,
    load: Option<RawLoad>,
}

#[derive(Deserialize)]
struct RawHistory {
    started_at: u64,
    mounts: BoundedVec<BoundedString<MX_MAX_MOUNT_PATH_BYTES>, MX_MAX_MOUNTS>,
    samples: BoundedVec<RawSample, MX_HISTORY_TICKS_USIZE>,
}

#[derive(Deserialize)]
struct RawPatch {
    new_mounts: BoundedVec<BoundedString<MX_MAX_MOUNT_PATH_BYTES>, MX_MAX_MOUNTS>,
    sample: RawSample,
}

#[expect(
    clippy::expect_used,
    reason = "postcard serialization into an in-memory Vec is infallible for derived serde types: no IO, no custom serializer errors"
)]
fn encode_canonical<T: Serialize>(value: &T) -> Vec<u8> {
    postcard::to_allocvec(value).expect("serializing to a Vec is infallible")
}

/// Encodes one validated [`History`] as canonical postcard bytes (`MXE-5`, `MXE-6`).
pub fn encode_snapshot(history: &History) -> Vec<u8> {
    encode_canonical(history)
}

/// Decodes and validates one canonical `metrics_history` v1 snapshot payload.
///
/// Rejects oversized buffers, malformed postcard bytes, non-minimal varints,
/// trailing bytes, and every validation rule violation.
///
/// # Errors
///
/// [`MetricsError::Bound`] over `MAX_SNAPSHOT_BYTES`, [`MetricsError::Decode`]
/// for malformed or non-canonical wire bytes, or any validation error.
pub fn decode_snapshot(bytes: &[u8]) -> Result<History, MetricsError> {
    if bytes.len() > VERIFIED_MAX_SNAPSHOT_BYTES {
        return Err(MetricsError::Bound {
            what: "snapshot_bytes",
        });
    }
    let raw: RawHistory = postcard::from_bytes(bytes).map_err(|_| MetricsError::Decode)?;
    let history = history_from_raw(raw)?;
    if encode_snapshot(&history) != bytes {
        return Err(MetricsError::Decode);
    }
    Ok(history)
}

/// Encodes one validated [`Patch`] as canonical postcard bytes (`MXE-5`, `MXE-6`).
pub fn encode_patch(patch: &Patch) -> Vec<u8> {
    encode_canonical(patch)
}

/// Decodes and structurally validates one canonical `metrics_history` v1 patch payload.
///
/// State-relative checks against existing `mounts` and `samples` run in
/// [`crate::apply_patch`].
///
/// # Errors
///
/// [`MetricsError::Bound`] over `MAX_SNAPSHOT_BYTES`, [`MetricsError::Decode`]
/// for malformed or non-canonical wire bytes, or any patch validation error.
pub fn decode_patch(bytes: &[u8]) -> Result<Patch, MetricsError> {
    if bytes.len() > VERIFIED_MAX_SNAPSHOT_BYTES {
        return Err(MetricsError::Bound {
            what: "patch_bytes",
        });
    }
    let raw: RawPatch = postcard::from_bytes(bytes).map_err(|_| MetricsError::Decode)?;
    let patch = patch_from_raw(raw)?;
    if encode_patch(&patch) != bytes {
        return Err(MetricsError::Decode);
    }
    Ok(patch)
}

fn history_from_raw(raw: RawHistory) -> Result<History, MetricsError> {
    let mounts = raw.mounts.0.into_iter().map(|s| s.0).collect();
    let samples = raw
        .samples
        .0
        .into_iter()
        .map(sample_from_raw)
        .collect::<Result<Vec<_>, _>>()?;
    History::try_new(raw.started_at, mounts, samples)
}

fn patch_from_raw(raw: RawPatch) -> Result<Patch, MetricsError> {
    let new_mounts = raw.new_mounts.0.into_iter().map(|s| s.0).collect();
    let sample = sample_from_raw(raw.sample)?;
    Patch::try_new(new_mounts, sample)
}

fn sample_from_raw(raw: RawSample) -> Result<Sample, MetricsError> {
    let cpu = raw.cpu.map(|entries| entries.0);
    let mem = raw
        .mem
        .map(|m| Mem::try_new(m.total, m.used, m.available))
        .transpose()?;
    let swap = raw
        .swap
        .map(|s| Swap::try_new(s.total, s.used))
        .transpose()?;
    let disks = raw
        .disks
        .0
        .into_iter()
        .map(|entry| entry.map(|d| Disk::try_new(d.total, d.used)).transpose())
        .collect::<Result<Vec<_>, _>>()?;
    let load = raw
        .load
        .map(|l| Load::try_new(l.one, l.five, l.fifteen))
        .transpose()?;
    Sample::try_new(
        raw.tick,
        cpu,
        raw.cpu_truncated,
        mem,
        swap,
        disks,
        raw.disks_truncated,
        load,
    )
}
