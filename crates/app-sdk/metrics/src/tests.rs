use lattice_rpc::MAX_FRAME_LEN;
use lattice_sync_state::{
    Batch, DeltaOp, DomainNode, DomainType, Node, Op, Path, StreamValidator, apply_batch,
    decode_node, encode_node, validate_tree,
};
use serde::Serialize;

use crate::bounds::{VERIFIED_MAX_FRAME_LEN, VERIFIED_MAX_SNAPSHOT_BYTES, WORST_PATCH_BYTES};
use crate::{
    Disk, History, Load, METRICS_DOMAIN_TYPE, METRICS_SCHEMA_VERSION, METRICS_STREAM,
    MX_HISTORY_TICKS, MX_INTERVAL_MS, MX_MAX_CPU_HUNDREDTHS, MX_MAX_CPUS, MX_MAX_MOUNT_PATH_BYTES,
    MX_MAX_MOUNTS, MX_STALE_TICKS, Mem, MetricsError, MetricsHistoryDomain, MetricsValidatorV1,
    Patch, Sample, Swap, apply_patch, apply_patch_bytes, decode_patch, decode_snapshot,
    encode_patch, encode_snapshot, metrics_history_domain, metrics_registry_v1,
    validate_metrics_v1,
};

const _: () = {
    assert!(VERIFIED_MAX_FRAME_LEN == MAX_FRAME_LEN);
    assert!(WORST_PATCH_BYTES + 64 <= MAX_FRAME_LEN);
};

#[derive(Serialize)]
struct WireMem {
    total: u64,
    used: u64,
    available: u64,
}

#[derive(Serialize)]
struct WireSwap {
    total: u64,
    used: u64,
}

#[derive(Clone, Serialize)]
struct WireDisk {
    total: u64,
    used: u64,
}

#[derive(Serialize)]
struct WireLoad {
    one: u32,
    five: u32,
    fifteen: u32,
}

#[derive(Serialize)]
struct WireSample {
    tick: u32,
    cpu: Option<Vec<Option<u16>>>,
    cpu_truncated: bool,
    mem: Option<WireMem>,
    swap: Option<WireSwap>,
    disks: Vec<Option<WireDisk>>,
    disks_truncated: bool,
    load: Option<WireLoad>,
}

#[derive(Serialize)]
struct WireHistory {
    started_at: u64,
    mounts: Vec<String>,
    samples: Vec<WireSample>,
}

#[derive(Serialize)]
struct WirePatch {
    new_mounts: Vec<String>,
    sample: WireSample,
}

fn wire_encode<T: Serialize>(value: &T) -> Vec<u8> {
    postcard::to_allocvec(value).expect("wire test serialization")
}

fn sample_with_tick(tick: u32, disk_count: usize) -> Sample {
    Sample::try_new(
        tick,
        Some(vec![Some(1_234), None]),
        false,
        Some(Mem::try_new(10_000, 4_000, 6_000).expect("valid mem")),
        Some(Swap::try_new(2_000, 500).expect("valid swap")),
        vec![Some(Disk::try_new(50_000, 20_000).expect("valid disk")); disk_count],
        false,
        Some(Load::try_new(125, 100, 75).expect("valid load")),
    )
    .expect("valid sample")
}

fn wire_sample_valid(tick: u32, disk_count: usize) -> WireSample {
    WireSample {
        tick,
        cpu: Some(vec![Some(500)]),
        cpu_truncated: false,
        mem: Some(WireMem {
            total: 100,
            used: 40,
            available: 60,
        }),
        swap: Some(WireSwap {
            total: 50,
            used: 10,
        }),
        disks: vec![
            Some(WireDisk {
                total: 200,
                used: 100
            });
            disk_count
        ],
        disks_truncated: false,
        load: Some(WireLoad {
            one: 1,
            five: 2,
            fifteen: 3,
        }),
    }
}

#[test]
fn constants_match_spec() {
    assert_eq!(MX_INTERVAL_MS, 5_000);
    assert_eq!(MX_HISTORY_TICKS, 720);
    assert_eq!(MX_STALE_TICKS, 4);
    assert_eq!(MX_MAX_CPUS, 256);
    assert_eq!(MX_MAX_MOUNTS, 16);
    assert_eq!(MX_MAX_MOUNT_PATH_BYTES, 256);
    assert_eq!(MX_MAX_CPU_HUNDREDTHS, 10_000);
    assert_eq!(METRICS_STREAM, "/metrics");
    assert_eq!(METRICS_SCHEMA_VERSION, 1);
    assert_eq!(METRICS_DOMAIN_TYPE, "metrics_history");
}

#[test]
fn value_types_and_getters_validate_invariants() {
    let mem = Mem::try_new(100, 100, 100).expect("boundary mem");
    assert_eq!((mem.total(), mem.used(), mem.available()), (100, 100, 100));
    assert_eq!(Mem::try_new(100, 101, 0), Err(MetricsError::InvalidMem));
    assert_eq!(Mem::try_new(100, 0, 101), Err(MetricsError::InvalidMem));

    let swap = Swap::try_new(100, 100).expect("boundary swap");
    assert_eq!((swap.total(), swap.used()), (100, 100));
    assert_eq!(Swap::try_new(100, 101), Err(MetricsError::InvalidSwap));

    let disk = Disk::try_new(100, 100).expect("boundary disk");
    assert_eq!((disk.total(), disk.used()), (100, 100));
    assert_eq!(Disk::try_new(100, 101), Err(MetricsError::InvalidDisk));

    let load = Load::try_new(10, 20, 30).expect("valid load");
    assert_eq!((load.one(), load.five(), load.fifteen()), (10, 20, 30));

    let sample = sample_with_tick(7, 1);
    assert_eq!(sample.tick(), 7);
    assert_eq!(sample.cpu(), Some(&[Some(1_234), None][..]));
    assert!(!sample.cpu_truncated());
    assert_eq!(
        sample.mem(),
        Some(Mem::try_new(10_000, 4_000, 6_000).unwrap())
    );
    assert_eq!(sample.swap(), Some(Swap::try_new(2_000, 500).unwrap()));
    assert_eq!(sample.disks().len(), 1);
    assert!(!sample.disks_truncated());
    assert_eq!(sample.load(), Some(Load::try_new(125, 100, 75).unwrap()));

    let history = History::try_new(42, vec!["/".to_owned()], vec![sample]).expect("valid history");
    assert_eq!(history.started_at(), 42);
    assert_eq!(history.mounts(), &["/".to_owned()]);
    assert_eq!(history.samples().len(), 1);

    let patch = Patch::try_new(vec!["/home".to_owned()], sample_with_tick(8, 2)).expect("patch");
    assert_eq!(patch.new_mounts(), &["/home".to_owned()]);
    assert_eq!(patch.sample().tick(), 8);
}

#[test]
fn error_codes_are_stable_and_distinct() {
    let cases = [
        (MetricsError::Decode, "metrics.decode"),
        (MetricsError::Bound { what: "x" }, "metrics.bound"),
        (MetricsError::ZeroStartedAt, "metrics.zero_started_at"),
        (MetricsError::DuplicateMount, "metrics.duplicate_mount"),
        (
            MetricsError::NonIncreasingTick,
            "metrics.non_increasing_tick",
        ),
        (MetricsError::WindowExceeded, "metrics.window_exceeded"),
        (MetricsError::CpuOutOfRange, "metrics.cpu_out_of_range"),
        (MetricsError::EmptyCpuSample, "metrics.empty_cpu_sample"),
        (
            MetricsError::InvalidCpuTruncation,
            "metrics.invalid_cpu_truncation",
        ),
        (
            MetricsError::InvalidDiskTruncation,
            "metrics.invalid_disk_truncation",
        ),
        (MetricsError::InvalidMem, "metrics.invalid_mem"),
        (MetricsError::InvalidSwap, "metrics.invalid_swap"),
        (MetricsError::InvalidDisk, "metrics.invalid_disk"),
        (
            MetricsError::DisksExceedMounts,
            "metrics.disks_exceed_mounts",
        ),
        (MetricsError::UnexpectedNode, "metrics.unexpected_node"),
    ];
    let mut codes = std::collections::BTreeSet::new();
    for (err, want) in cases {
        assert_eq!(err.code(), want, "case={want}");
        assert!(codes.insert(err.code()), "duplicate code={want}");
    }
}

#[test]
fn snapshot_and_patch_encode_match_wire_layout_and_roundtrip() {
    let sample = sample_with_tick(0, 1);
    let history = History::try_new(
        1_700_000_000_000,
        vec!["/".to_owned()],
        vec![sample.clone()],
    )
    .expect("valid history");
    let wire = WireHistory {
        started_at: 1_700_000_000_000,
        mounts: vec!["/".to_owned()],
        samples: vec![WireSample {
            tick: 0,
            cpu: Some(vec![Some(1_234), None]),
            cpu_truncated: false,
            mem: Some(WireMem {
                total: 10_000,
                used: 4_000,
                available: 6_000,
            }),
            swap: Some(WireSwap {
                total: 2_000,
                used: 500,
            }),
            disks: vec![Some(WireDisk {
                total: 50_000,
                used: 20_000,
            })],
            disks_truncated: false,
            load: Some(WireLoad {
                one: 125,
                five: 100,
                fifteen: 75,
            }),
        }],
    };
    let encoded = encode_snapshot(&history);
    assert_eq!(encoded, wire_encode(&wire));
    assert_eq!(decode_snapshot(&encoded).expect("roundtrip"), history);

    let patch = Patch::try_new(vec!["/var".to_owned()], sample).expect("valid patch");
    let encoded_patch = encode_patch(&patch);
    let wire_patch = WirePatch {
        new_mounts: vec!["/var".to_owned()],
        sample: wire.samples.into_iter().next().unwrap(),
    };
    assert_eq!(encoded_patch, wire_encode(&wire_patch));
    assert_eq!(
        decode_patch(&encoded_patch).expect("patch roundtrip"),
        patch
    );
}

#[test]
fn validation_rejects_zero_started_at_and_invalid_mounts() {
    assert_eq!(
        History::try_new(0, vec![], vec![]),
        Err(MetricsError::ZeroStartedAt)
    );
    assert_eq!(
        History::try_new(1, vec!["/".to_owned(), "/".to_owned()], vec![]),
        Err(MetricsError::DuplicateMount)
    );
    let exact_mount = "a".repeat(MX_MAX_MOUNT_PATH_BYTES);
    assert!(History::try_new(1, vec![exact_mount], vec![]).is_ok());
    let long_mount = "a".repeat(MX_MAX_MOUNT_PATH_BYTES + 1);
    assert_eq!(
        History::try_new(1, vec![long_mount], vec![]),
        Err(MetricsError::Bound { what: "mount_path" })
    );
    let too_many_mounts: Vec<String> = (0..=MX_MAX_MOUNTS).map(|i| format!("/m{i}")).collect();
    assert_eq!(
        History::try_new(1, too_many_mounts, vec![]),
        Err(MetricsError::Bound { what: "mounts" })
    );
}

#[test]
fn validation_rejects_invalid_sample_count_ticks_and_window() {
    let full_samples: Vec<Sample> = (0..MX_HISTORY_TICKS)
        .map(|t| sample_with_tick(t, 0))
        .collect();
    assert!(History::try_new(1, vec![], full_samples.clone()).is_ok());
    let mut too_many_samples = full_samples;
    too_many_samples.push(sample_with_tick(MX_HISTORY_TICKS, 0));
    assert_eq!(
        History::try_new(1, vec![], too_many_samples),
        Err(MetricsError::Bound { what: "samples" })
    );
    assert_eq!(
        History::try_new(
            1,
            vec![],
            vec![sample_with_tick(5, 0), sample_with_tick(5, 0)]
        ),
        Err(MetricsError::NonIncreasingTick)
    );
    assert_eq!(
        History::try_new(
            1,
            vec![],
            vec![sample_with_tick(5, 0), sample_with_tick(4, 0)]
        ),
        Err(MetricsError::NonIncreasingTick)
    );
    assert_eq!(
        History::try_new(
            1,
            vec![],
            vec![
                sample_with_tick(10, 0),
                sample_with_tick(10 + MX_HISTORY_TICKS, 0)
            ]
        ),
        Err(MetricsError::WindowExceeded)
    );
    assert!(
        History::try_new(
            1,
            vec![],
            vec![
                sample_with_tick(10, 0),
                sample_with_tick(10 + MX_HISTORY_TICKS - 1, 0)
            ]
        )
        .is_ok()
    );
}

#[test]
fn validation_rejects_invalid_cpu() {
    assert_eq!(
        Sample::try_new(0, Some(vec![]), false, None, None, vec![], false, None),
        Err(MetricsError::EmptyCpuSample)
    );
    assert_eq!(
        Sample::try_new(
            0,
            Some(vec![None, None]),
            false,
            None,
            None,
            vec![],
            false,
            None
        ),
        Err(MetricsError::EmptyCpuSample)
    );
    assert_eq!(
        Sample::try_new(
            0,
            Some(vec![Some(MX_MAX_CPU_HUNDREDTHS + 1)]),
            false,
            None,
            None,
            vec![],
            false,
            None
        ),
        Err(MetricsError::CpuOutOfRange)
    );
    assert_eq!(
        Sample::try_new(
            0,
            Some(vec![Some(0); MX_MAX_CPUS + 1]),
            false,
            None,
            None,
            vec![],
            false,
            None
        ),
        Err(MetricsError::Bound { what: "cpu" })
    );
    assert!(
        Sample::try_new(
            0,
            Some(vec![Some(MX_MAX_CPU_HUNDREDTHS)]),
            false,
            None,
            None,
            vec![],
            false,
            None
        )
        .is_ok()
    );
}

#[test]
fn validation_rejects_invalid_cpu_truncation() {
    assert_eq!(
        Sample::try_new(0, None, true, None, None, vec![], false, None),
        Err(MetricsError::InvalidCpuTruncation)
    );
    assert_eq!(
        Sample::try_new(
            0,
            Some(vec![Some(0); MX_MAX_CPUS - 1]),
            true,
            None,
            None,
            vec![],
            false,
            None
        ),
        Err(MetricsError::InvalidCpuTruncation)
    );
    assert!(
        Sample::try_new(
            0,
            Some(vec![Some(0); MX_MAX_CPUS]),
            true,
            None,
            None,
            vec![],
            false,
            None
        )
        .is_ok()
    );
}

#[test]
fn validation_rejects_invalid_disk_truncation_and_counts() {
    assert_eq!(
        Sample::try_new(
            0,
            None,
            false,
            None,
            None,
            vec![None; MX_MAX_MOUNTS - 1],
            true,
            None
        ),
        Err(MetricsError::InvalidDiskTruncation)
    );
    let sixteen_mounts: Vec<String> = (0..MX_MAX_MOUNTS).map(|i| format!("/m{i}")).collect();
    let trunc_sample = Sample::try_new(
        0,
        None,
        false,
        None,
        None,
        vec![None; MX_MAX_MOUNTS],
        true,
        None,
    )
    .expect("sample valid on its own");
    assert_eq!(
        History::try_new(1, vec!["/".to_owned()], vec![trunc_sample.clone()]),
        Err(MetricsError::DisksExceedMounts)
    );
    assert!(History::try_new(1, sixteen_mounts, vec![trunc_sample]).is_ok());
    assert_eq!(
        History::try_new(1, vec![], vec![sample_with_tick(0, 1)]),
        Err(MetricsError::DisksExceedMounts)
    );
}

#[test]
fn wire_decode_rejects_trailing_noncanonical_and_oversized() {
    let valid = History::try_new(1, vec!["/".to_owned()], vec![sample_with_tick(0, 1)])
        .expect("valid history");
    let mut bytes = encode_snapshot(&valid);
    bytes.push(0);
    assert_eq!(decode_snapshot(&bytes), Err(MetricsError::Decode));

    let valid_patch = Patch::try_new(vec![], sample_with_tick(1, 1)).expect("valid patch");
    let mut patch_bytes = encode_patch(&valid_patch);
    patch_bytes.push(0);
    assert_eq!(decode_patch(&patch_bytes), Err(MetricsError::Decode));

    let non_canonical = [0x81_u8, 0x00, 0x00, 0x00];
    assert_eq!(decode_snapshot(&non_canonical), Err(MetricsError::Decode));

    assert_eq!(
        decode_snapshot(&vec![0_u8; VERIFIED_MAX_SNAPSHOT_BYTES + 1]),
        Err(MetricsError::Bound {
            what: "snapshot_bytes"
        })
    );
    assert_eq!(
        decode_patch(&vec![0_u8; VERIFIED_MAX_SNAPSHOT_BYTES + 1]),
        Err(MetricsError::Bound {
            what: "patch_bytes"
        })
    );
}

#[test]
fn wire_decode_rejects_invalid_history_variants() {
    let invalid_wires: Vec<(&str, WireHistory)> = vec![
        (
            "zero_started_at",
            WireHistory {
                started_at: 0,
                mounts: vec![],
                samples: vec![],
            },
        ),
        (
            "duplicate_mount",
            WireHistory {
                started_at: 1,
                mounts: vec!["/a".to_owned(), "/a".to_owned()],
                samples: vec![],
            },
        ),
        (
            "over_mount_count",
            WireHistory {
                started_at: 1,
                mounts: (0..=MX_MAX_MOUNTS).map(|i| format!("/m{i}")).collect(),
                samples: vec![],
            },
        ),
    ];
    for (name, bad) in invalid_wires {
        assert!(decode_snapshot(&wire_encode(&bad)).is_err(), "case={name}");
    }
}

#[test]
fn wire_decode_rejects_invalid_sample_variants() {
    let bad_samples: Vec<(&str, Vec<String>, WireSample)> = vec![
        (
            "bad_mem",
            vec![],
            WireSample {
                mem: Some(WireMem {
                    total: 10,
                    used: 11,
                    available: 0,
                }),
                ..wire_sample_valid(0, 0)
            },
        ),
        (
            "bad_swap",
            vec![],
            WireSample {
                swap: Some(WireSwap {
                    total: 10,
                    used: 11,
                }),
                ..wire_sample_valid(0, 0)
            },
        ),
        (
            "bad_disk",
            vec!["/".to_owned()],
            WireSample {
                disks: vec![Some(WireDisk {
                    total: 10,
                    used: 11,
                })],
                ..wire_sample_valid(0, 1)
            },
        ),
        (
            "all_none_cpu",
            vec![],
            WireSample {
                cpu: Some(vec![None]),
                ..wire_sample_valid(0, 0)
            },
        ),
    ];
    for (name, mounts, sample) in bad_samples {
        let bad = WireHistory {
            started_at: 1,
            mounts,
            samples: vec![sample],
        };
        assert!(decode_snapshot(&wire_encode(&bad)).is_err(), "case={name}");
    }
}

#[test]
fn apply_patch_appends_and_evicts_at_history_window_boundary() {
    let mut history = History::try_new(100, vec![], vec![]).expect("empty history");
    for tick in 0..MX_HISTORY_TICKS {
        let new_mounts = if tick == 0 {
            vec!["/".to_owned()]
        } else {
            vec![]
        };
        let patch = Patch::try_new(new_mounts, sample_with_tick(tick, 1)).expect("valid patch");
        history = apply_patch(&history, &patch).expect("valid apply");
    }
    // Tick 719 < 720: tick 0 must NOT be evicted; all 720 ticks remain.
    assert_eq!(history.samples().len(), MX_HISTORY_TICKS as usize);
    assert_eq!(history.samples().first().unwrap().tick(), 0);
    assert_eq!(history.samples().last().unwrap().tick(), 719);

    // Tick 720 evicts tick 0 (720 - 720 = 0), keeping ticks 1..=720.
    let patch_720 = Patch::try_new(vec!["/var".to_owned()], sample_with_tick(720, 2)).unwrap();
    let after_720 = apply_patch(&history, &patch_720).expect("tick 720 apply");
    assert_eq!(after_720.mounts(), &["/".to_owned(), "/var".to_owned()]);
    assert_eq!(after_720.samples().len(), MX_HISTORY_TICKS as usize);
    assert_eq!(after_720.samples().first().unwrap().tick(), 1);
    assert_eq!(after_720.samples().last().unwrap().tick(), 720);

    // A jump to tick 1000 evicts everything <= 280.
    let patch_1000 = Patch::try_new(vec![], sample_with_tick(1_000, 2)).unwrap();
    let after_1000 = apply_patch(&after_720, &patch_1000).expect("jump apply");
    assert_eq!(after_1000.samples().first().unwrap().tick(), 281);
    assert_eq!(after_1000.samples().last().unwrap().tick(), 1_000);
    assert_eq!(after_1000.samples().len(), 720 - 280 + 1);

    // Bytes helper matches struct apply
    let next_bytes =
        apply_patch_bytes(&encode_snapshot(&after_720), &encode_patch(&patch_1000)).unwrap();
    assert_eq!(next_bytes, encode_snapshot(&after_1000));

    // Reject duplicate mount or non-increasing tick in patch
    let dup_mount = Patch::try_new(vec!["/".to_owned()], sample_with_tick(1_001, 2)).unwrap();
    assert_eq!(
        apply_patch(&after_1000, &dup_mount),
        Err(MetricsError::DuplicateMount)
    );
    let stale_tick = Patch::try_new(vec![], sample_with_tick(1_000, 2)).unwrap();
    assert_eq!(
        apply_patch(&after_1000, &stale_tick),
        Err(MetricsError::NonIncreasingTick)
    );
}

#[test]
fn domain_type_and_sync_state_registry_enforce_mxe1_to_mxe4() {
    let domain: MetricsHistoryDomain = metrics_history_domain();
    assert_eq!(domain, MetricsHistoryDomain::new());
    assert_eq!(domain.type_name(), METRICS_DOMAIN_TYPE);
    assert_eq!(domain.version(), METRICS_SCHEMA_VERSION);

    let registry = metrics_registry_v1();
    let h0 = History::try_new(999, vec!["/".to_owned()], vec![sample_with_tick(0, 1)]).unwrap();
    let mut tree = h0.to_node();
    assert!(validate_metrics_v1(&tree));
    assert!(MetricsValidatorV1.validate(&tree));
    assert!(validate_tree(&tree, &registry).is_ok());

    let encoded_tree = encode_node(&tree);
    let decoded_tree = decode_node(&encoded_tree, &registry).expect("decode node");
    assert_eq!(History::from_node(&decoded_tree).unwrap(), h0);

    let patch = Patch::try_new(vec!["/tmp".to_owned()], sample_with_tick(1, 2)).unwrap();
    let batch = Batch::new(vec![DeltaOp::new(
        Path::root(),
        Op::DomainPatch {
            payload: encode_patch(&patch),
        },
    )]);
    apply_batch(&mut tree, &batch, &registry).expect("batch applies");
    let h1 = History::from_node(&tree).expect("valid post-batch history");
    assert_eq!(h1.mounts(), &["/".to_owned(), "/tmp".to_owned()]);
    assert_eq!(h1.samples().len(), 2);

    // DomainType trait methods directly
    let snap_bytes = encode_snapshot(&h0);
    assert!(domain.validate(&snap_bytes));
    assert!(!domain.validate(&[0xFF]));
    assert!(
        domain
            .apply_patch(&snap_bytes, &encode_patch(&patch))
            .is_some()
    );
    assert!(domain.apply_patch(&snap_bytes, &[0xFF]).is_none());

    // Corrupt patch fails atomically
    let bad_batch = Batch::new(vec![DeltaOp::new(
        Path::root(),
        Op::DomainPatch {
            payload: encode_patch(&Patch::try_new(vec![], sample_with_tick(0, 1)).unwrap()),
        },
    )]);
    assert!(apply_batch(&mut tree, &bad_batch, &registry).is_err());
    assert_eq!(History::from_node(&tree).unwrap(), h1);
}

#[test]
fn validator_rejects_non_matching_root_nodes() {
    let h0 = History::try_new(999, vec!["/".to_owned()], vec![sample_with_tick(0, 1)]).unwrap();
    let snap_bytes = encode_snapshot(&h0);
    assert!(!validate_metrics_v1(&Node::Null));
    assert_eq!(
        History::from_node(&Node::Null),
        Err(MetricsError::UnexpectedNode)
    );
    let wrong_version = Node::Domain(DomainNode {
        type_name: METRICS_DOMAIN_TYPE.to_owned(),
        version: 2,
        payload: snap_bytes,
    });
    assert!(!validate_metrics_v1(&wrong_version));
    assert_eq!(
        History::from_node(&wrong_version),
        Err(MetricsError::UnexpectedNode)
    );
}

#[test]
fn worst_case_snapshot_and_patch_fit_spec_budgets() {
    let mounts: Vec<String> = (0..MX_MAX_MOUNTS).map(|i| format!("/{i:0>255}")).collect();
    let cpus = vec![Some(MX_MAX_CPU_HUNDREDTHS); MX_MAX_CPUS];
    let disks = vec![Some(Disk::try_new(u64::MAX, u64::MAX / 2).unwrap()); MX_MAX_MOUNTS];
    let samples: Vec<Sample> = (0..MX_HISTORY_TICKS)
        .map(|tick| {
            Sample::try_new(
                tick,
                Some(cpus.clone()),
                true,
                Some(Mem::try_new(u64::MAX, u64::MAX / 2, u64::MAX / 2).unwrap()),
                Some(Swap::try_new(u64::MAX, u64::MAX / 4).unwrap()),
                disks.clone(),
                true,
                Some(Load::try_new(u32::MAX, u32::MAX, u32::MAX).unwrap()),
            )
            .unwrap()
        })
        .collect();
    let worst_history = History::try_new(u64::MAX, mounts.clone(), samples).unwrap();
    let snap_bytes = encode_snapshot(&worst_history);
    assert!(
        snap_bytes.len() + 64 <= VERIFIED_MAX_SNAPSHOT_BYTES,
        "MXE-10 encoded={} bytes",
        snap_bytes.len()
    );

    let worst_patch =
        Patch::try_new(mounts, worst_history.samples().last().unwrap().clone()).unwrap();
    let patch_bytes = encode_patch(&worst_patch);
    assert!(
        patch_bytes.len() + 64 <= MAX_FRAME_LEN,
        "MXE-13 encoded={} bytes",
        patch_bytes.len()
    );
}
