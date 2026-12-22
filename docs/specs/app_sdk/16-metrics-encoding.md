# Metrics encoding

Status: draft
Owns: the `metrics_history` domain type: snapshot encoding, patch encoding, pure apply, validation, bounds, and the byte budget of the `/metrics` stream.

Abstract: this child of [16-metrics.md](16-metrics.md) defines how the 1 h metrics history fits one sync state tree. The root of `/metrics` is one domain node per [../core/04-sync-state.md](../core/04-sync-state.md), because 720 samples of primitive nodes would exceed the tree node bound. Field widths follow postcard per [../core/03-rpc.md](../core/03-rpc.md).

## Root

- MXE-1: The root of `/metrics` is a domain node with type name exactly `metrics_history` and version 1.
- MXE-2: The `/metrics` stream family registers one schema-version-1 validator per SP-116 of [../core/04-sync-state.md](../core/04-sync-state.md).
- MXE-3: That validator accepts only a root matching MXE-1 whose payload passes the validation table below.
- MXE-4: A domain node counts as one node, so the history never approaches `MAX_NODES` of [../core/04-sync-state.md](../core/04-sync-state.md).

## Snapshot payload

```text
History { started_at: u64, mounts: seq<string>, samples: seq<Sample> }
Sample  { tick: u32, cpu: Option<seq<Option<u16>>>, cpu_truncated: bool,
          mem: Option<Mem>, swap: Option<Swap>,
          disks: seq<Option<Disk>>, disks_truncated: bool, load: Option<Load> }
Mem     { total: u64, used: u64, available: u64 }
Swap    { total: u64, used: u64 }
Disk    { total: u64, used: u64 }
Load    { one: u32, five: u32, fifteen: u32 }
```

| Field | Rule |
|---|---|
| `started_at` | Per MX-15 of [16-metrics.md](16-metrics.md) |
| `mounts` | Mount-point paths, append-only within one incarnation |
| `samples` | Oldest first |
| `tick` | Tick index per MX-14 |
| `cpu` | `None` when the whole CPU metric is missing, including the first sample per MX-7 |
| `disks[i]` | Reading of `mounts[i]`; `None` when missing |
| `load` | Hundredths per the metric table of [16-metrics.md](16-metrics.md) |

- MXE-5: `Option` and `seq` encode as postcard options and sequences.
- MXE-6: The payload is canonical: equal histories encode to identical bytes.
- MXE-14: A sample with no present CPU value encodes `cpu` as `None`, never as `Some` of an all-`None` list.

## Patch payload

```text
Patch { new_mounts: seq<string>, sample: Sample }
```

Pure apply runs these steps in order.

1. Append `new_mounts` to `mounts`.
2. Append `sample` to `samples`.
3. Remove every sample whose tick is at most `sample.tick − MX_HISTORY_TICKS`, using saturating subtraction so nothing is removed while `sample.tick < MX_HISTORY_TICKS`.

- MXE-7: Apply is a pure deterministic function of the old payload and the patch.
- MXE-8: The owner emits exactly one patch per taken sample.
- MXE-9: A patch whose result fails validation is corruption → desync per SP-41 of [../core/04-sync-state.md](../core/04-sync-state.md).

## Validation

| Check | Rule |
|---|---|
| `started_at` | Nonzero |
| `mounts` | Duplicate-free, each at most `MX_MAX_MOUNT_PATH_BYTES` |
| mount count | At most `MX_MAX_MOUNTS` |
| `samples` | At most `MX_HISTORY_TICKS` entries |
| `tick` | Strictly increasing |
| window | Last tick minus first tick below `MX_HISTORY_TICKS` |
| `cpu` | At most `MX_MAX_CPUS` entries, each at most 10000; `Some` holds at least one present value |
| `cpu_truncated` | When set, `cpu` is `Some` with exactly `MX_MAX_CPUS` entries |
| `disks_truncated` | When set, `mounts` and `disks` each hold exactly `MX_MAX_MOUNTS` entries |
| `mem` | `used` and `available` each at most `total` |
| `swap`, `disks[i]` | `used` at most `total` |
| `disks` | Length at most the `mounts` length |
| trailing bytes | None |

## Byte budget

The snapshot must fit `MAX_SNAPSHOT_BYTES` (1,048,512 bytes) of [../core/04-sync-resume.md](../core/04-sync-resume.md), because no chunking exists in v1.

| Part | Worst-case bytes |
|---|---|
| One sample, `C` CPUs, `M` mounts | `80 + 3C + 21M` |
| Mount table | `2 + M × (2 + MX_MAX_MOUNT_PATH_BYTES)` |
| `started_at`, sample count | `12` |
| Domain node envelope | `64` |

- MXE-10: `MX_HISTORY_TICKS × (80 + 3 × MX_MAX_CPUS + 21 × MX_MAX_MOUNTS)` plus the mount table, header, and envelope is at most `MAX_SNAPSHOT_BYTES`.
- MXE-11: The bound constants are code consts chosen to satisfy MXE-10.
- MXE-12: `MX_MAX_CPUS` and `MX_MAX_MOUNTS` are below 16384, so each sequence length fits a 2-byte varint.
- MXE-13: One patch is at most one sample plus `new_mounts`, which fits `MAX_FRAME_LEN` of [../core/03-rpc.md](../core/03-rpc.md).
- MXE-15: A new mount appearing after `mounts` reached `MX_MAX_MOUNTS` sets `disks_truncated` on the sample and is skipped; the incarnation does not reset.

Illustration only, not normative: 256 CPUs, 16 mounts, and 256-byte paths give 852,480 sample bytes plus 4,130 table bytes.

| Constant | Meaning | Value |
|---|---|---|
| `MX_MAX_CPUS` | Most CPU entries in one sample | code const |
| `MX_MAX_MOUNTS` | Most entries in `mounts` | code const |
| `MX_MAX_MOUNT_PATH_BYTES` | Largest mount-point path | code const |

## Open questions

None.
