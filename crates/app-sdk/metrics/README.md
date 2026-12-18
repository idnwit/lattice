# lattice-metrics

Pure `metrics_history` v1 domain type for the worker `/metrics` sync stream:
canonical snapshot and patch codecs, validation, pure deterministic patch apply,
spec bounds, and `DomainType` / `StreamValidator` integration over
`lattice-sync-state`. Implements `docs/specs/app_sdk/16-metrics.md` and
`docs/specs/app_sdk/16-metrics-encoding.md`. The crate owns no procfs/statvfs
sampling, clocks, timers, or sync transport.

## Quick start

```rust
use lattice_metrics::{
    Disk, History, Load, Mem, Patch, Sample, Swap, apply_patch, decode_snapshot,
    encode_snapshot,
};

let initial = History::try_new(1_700_000_000_000, vec![], vec![]).expect("valid empty history");
let sample = Sample::try_new(
    0,
    None,
    false,
    Some(Mem::try_new(8_192, 2_048, 6_144).expect("valid mem")),
    Some(Swap::try_new(1_024, 0).expect("valid swap")),
    vec![Some(Disk::try_new(100_000, 40_000).expect("valid disk"))],
    false,
    Some(Load::try_new(125, 110, 95).expect("valid load")),
)
.expect("valid sample");
let patch = Patch::try_new(vec!["/".to_owned()], sample).expect("valid patch");
let updated = apply_patch(&initial, &patch).expect("valid apply");
let bytes = encode_snapshot(&updated);
assert_eq!(decode_snapshot(&bytes).expect("canonical round-trip"), updated);
```

Register the domain type and whole-tree validator in a `/metrics` stream
registry:

```rust
use lattice_metrics::{
    METRICS_DOMAIN_TYPE, METRICS_SCHEMA_VERSION, MetricsHistoryDomain, metrics_history_domain,
    metrics_registry_v1,
};
use lattice_sync_state::DomainType;

let domain: MetricsHistoryDomain = metrics_history_domain();
assert_eq!(domain.type_name(), METRICS_DOMAIN_TYPE);
assert_eq!(domain.version(), METRICS_SCHEMA_VERSION);
let registry = metrics_registry_v1();
drop(registry);
```

## Interface

- [`History`] is the retained 1-hour history `{ started_at, mounts, samples }`.
  `started_at` is nonzero Unix milliseconds, `mounts` is duplicate-free up to
  [`MX_MAX_MOUNTS`] paths of at most [`MX_MAX_MOUNT_PATH_BYTES`] bytes, and
  `samples` holds at most [`MX_HISTORY_TICKS`] entries with strictly increasing
  ticks and window span below `MX_HISTORY_TICKS`.
- [`Sample`] carries `{ tick, cpu, cpu_truncated, mem, swap, disks,
  disks_truncated, load }`, with [`Mem`], [`Swap`], [`Disk`], and [`Load`]
  enforcing `used <= total` and `available <= total`. Per `MXE-14`, `cpu` is
  `None` when no CPU reading is present and every `Some` value is at most
  [`MX_MAX_CPU_HUNDREDTHS`] (10000).
- [`Patch`] holds `{ new_mounts, sample }`. [`apply_patch`] and
  [`apply_patch_bytes`] append `new_mounts` and `sample`, evict samples whose
  tick is at most `sample.tick - MX_HISTORY_TICKS` when `sample.tick >=
  MX_HISTORY_TICKS`, and re-validate the resulting [`History`].
- [`encode_snapshot`], [`decode_snapshot`], [`encode_patch`], and
  [`decode_patch`] enforce canonical postcard encoding: oversized payloads,
  malformed encodings, non-minimal varints, trailing bytes, and any invariant
  failure are rejected.
- [`MetricsHistoryDomain`] and [`MetricsValidatorV1`] implement
  [`DomainType`](lattice_sync_state::DomainType) and
  [`StreamValidator`](lattice_sync_state::StreamValidator) for
  [`METRICS_DOMAIN_TYPE`] (`metrics_history`) version [`METRICS_SCHEMA_VERSION`]
  (`1`) on stream [`METRICS_STREAM`] (`/metrics`); [`metrics_registry_v1`] and
  [`validate_metrics_v1`] wire them for `lattice-sync-state`.

## Constants and invariants

Sampling and retention constants live in [`MX_INTERVAL_MS`] (5000 ms),
[`MX_HISTORY_TICKS`] (720), [`MX_STALE_TICKS`] (4), [`MX_MAX_CPUS`] (256),
[`MX_MAX_MOUNTS`] (16), [`MX_MAX_MOUNT_PATH_BYTES`] (256), and
[`MX_MAX_CPU_HUNDREDTHS`] (10000). Compile-time assertions verify `MXE-10`
through `MXE-13`: worst-case snapshot plus 64-byte domain envelope fits
`MAX_SNAPSHOT_BYTES` (1,048,512 bytes), sequence bounds fit 2-byte varints,
and one patch fits one RPC frame.

## Errors

All construction, decode, and apply failures return [`MetricsError`], each with
a stable [`MetricsError::code`] in the `metrics.` namespace and no raw wire
bytes.
