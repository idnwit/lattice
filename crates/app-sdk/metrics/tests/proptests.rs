//! Fixed-seed proptests of `metrics_history` v1 invariants
//! (`docs/specs/app_sdk/16-metrics-encoding.md`).

#![expect(
    clippy::expect_used,
    reason = "generated values in proptest strategies are valid by construction"
)]

use lattice_metrics::{
    Disk, History, Load, MX_HISTORY_TICKS, MX_MAX_CPU_HUNDREDTHS, MX_MAX_CPUS,
    MX_MAX_MOUNT_PATH_BYTES, MX_MAX_MOUNTS, Mem, Patch, Sample, Swap, apply_patch,
    apply_patch_bytes, decode_patch, decode_snapshot, encode_patch, encode_snapshot,
    metrics_registry_v1, validate_metrics_v1,
};
use lattice_sync_state::{decode_node, encode_node, validate_tree};
use proptest::prelude::*;
use proptest::test_runner::RngSeed;

fn fixed_cases(cases: u32) -> ProptestConfig {
    ProptestConfig {
        cases,
        rng_seed: RngSeed::Fixed(0x5eed_0000_0000_0074),
        ..ProptestConfig::default()
    }
}

fn arb_mem() -> impl Strategy<Value = Option<Mem>> {
    prop::option::of(
        (any::<u64>(), any::<u64>(), any::<u64>()).prop_map(|(a, b, c)| {
            let total = a.max(b).max(c);
            Mem::try_new(total, b.min(total), c.min(total)).expect("valid mem")
        }),
    )
}

fn arb_swap() -> impl Strategy<Value = Option<Swap>> {
    prop::option::of((any::<u64>(), any::<u64>()).prop_map(|(a, b)| {
        let total = a.max(b);
        Swap::try_new(total, b.min(total)).expect("valid swap")
    }))
}

fn arb_disk() -> impl Strategy<Value = Option<Disk>> {
    prop::option::of((any::<u64>(), any::<u64>()).prop_map(|(a, b)| {
        let total = a.max(b);
        Disk::try_new(total, b.min(total)).expect("valid disk")
    }))
}

fn arb_load() -> impl Strategy<Value = Option<Load>> {
    prop::option::of(
        (any::<u32>(), any::<u32>(), any::<u32>()).prop_map(|(one, five, fifteen)| {
            Load::try_new(one, five, fifteen).expect("valid load")
        }),
    )
}

fn arb_cpu() -> impl Strategy<Value = (Option<Vec<Option<u16>>>, bool)> {
    prop_oneof![
        Just((None, false)),
        (
            prop::collection::vec(prop::option::of(0_u16..=MX_MAX_CPU_HUNDREDTHS), 1..=16),
            0_u16..=MX_MAX_CPU_HUNDREDTHS,
            0usize..16,
        )
            .prop_map(|(mut vec, present, idx)| {
                let pos = idx % vec.len();
                vec[pos] = Some(present);
                (Some(vec), false)
            }),
        (0_u16..=MX_MAX_CPU_HUNDREDTHS, 0usize..MX_MAX_CPUS).prop_map(|(present, idx)| {
            let mut vec = vec![None; MX_MAX_CPUS];
            vec[idx] = Some(present);
            (Some(vec), true)
        }),
    ]
}

fn arb_sample(tick: u32, max_disks: usize) -> impl Strategy<Value = Sample> {
    (
        arb_cpu(),
        arb_mem(),
        arb_swap(),
        prop::collection::vec(arb_disk(), 0..=max_disks),
        arb_load(),
    )
        .prop_map(move |((cpu, cpu_truncated), mem, swap, disks, load)| {
            Sample::try_new(tick, cpu, cpu_truncated, mem, swap, disks, false, load)
                .expect("valid sample")
        })
}

fn arb_mount_name() -> impl Strategy<Value = String> {
    "[a-z0-9/_-]{1,24}".prop_map(|s| format!("/{s}"))
}

fn arb_history() -> impl Strategy<Value = History> {
    (
        1_u64..=u64::MAX,
        prop::collection::btree_set(arb_mount_name(), 0..=MX_MAX_MOUNTS),
        0_u32..10_000,
        prop::collection::btree_set(0_u32..MX_HISTORY_TICKS, 0..=16),
    )
        .prop_flat_map(|(started_at, mount_set, base_tick, offsets)| {
            let mounts: Vec<String> = mount_set.into_iter().collect();
            let max_disks = mounts.len();
            let samples_strat: Vec<_> = offsets
                .into_iter()
                .map(|off| arb_sample(base_tick + off, max_disks))
                .collect();
            (Just(started_at), Just(mounts), samples_strat)
        })
        .prop_map(|(started_at, mounts, samples)| {
            History::try_new(started_at, mounts, samples).expect("valid history")
        })
}

proptest! {
    #![proptest_config(fixed_cases(64))]

    #[test]
    fn canonical_snapshot_roundtrips_and_validates_in_sync_tree(history in arb_history()) {
        let bytes = encode_snapshot(&history);
        let decoded = decode_snapshot(&bytes).expect("canonical roundtrip");
        prop_assert_eq!(&decoded, &history);
        prop_assert_eq!(encode_snapshot(&decoded), bytes);

        let registry = metrics_registry_v1();
        let node = history.to_node();
        prop_assert!(validate_metrics_v1(&node));
        validate_tree(&node, &registry).expect("valid sync tree");
        let node_bytes = encode_node(&node);
        let decoded_node = decode_node(&node_bytes, &registry).expect("node roundtrip");
        prop_assert_eq!(History::from_node(&decoded_node).expect("from_node"), history);
    }

    #[test]
    fn patch_apply_preserves_invariants_and_matches_bytes(
        history in arb_history(),
        tick_step in 1_u32..=2_000,
        extra_mounts in prop::collection::btree_set(arb_mount_name(), 0..=4),
    ) {
        let next_tick = history
            .samples()
            .last()
            .map_or(tick_step, |s| s.tick().saturating_add(tick_step));
        let new_mounts: Vec<String> = extra_mounts
            .into_iter()
            .filter(|m| !history.mounts().contains(m) && m.len() <= MX_MAX_MOUNT_PATH_BYTES)
            .take(MX_MAX_MOUNTS - history.mounts().len())
            .collect();
        let total_mounts = history.mounts().len() + new_mounts.len();
        let sample = Sample::try_new(
            next_tick,
            None,
            false,
            None,
            None,
            vec![None; total_mounts],
            false,
            None,
        )
        .expect("valid sample");
        let patch = Patch::try_new(new_mounts, sample).expect("valid patch");

        let patch_bytes = encode_patch(&patch);
        prop_assert_eq!(decode_patch(&patch_bytes).expect("patch roundtrip"), patch.clone());

        let updated = apply_patch(&history, &patch).expect("apply succeeds");
        let updated_bytes = apply_patch_bytes(&encode_snapshot(&history), &patch_bytes)
            .expect("bytes apply succeeds");
        prop_assert_eq!(updated_bytes, encode_snapshot(&updated));

        if next_tick < MX_HISTORY_TICKS {
            prop_assert_eq!(updated.samples().len(), history.samples().len() + 1);
        } else {
            let cutoff = next_tick - MX_HISTORY_TICKS;
            prop_assert!(updated.samples().iter().all(|s| s.tick() > cutoff));
        }
    }

    #[test]
    fn arbitrary_bytes_never_panic_on_decode(bytes in prop::collection::vec(any::<u8>(), 0..512)) {
        if let Ok(history) = decode_snapshot(&bytes) {
            prop_assert_eq!(encode_snapshot(&history), bytes.clone());
        }
        if let Ok(patch) = decode_patch(&bytes) {
            prop_assert_eq!(encode_patch(&patch), bytes);
        }
    }
}
