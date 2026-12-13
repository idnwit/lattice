//! Property tests of the package codec with a fixed seed
//! (`.rules/verification.md` › CI).
#![expect(
    clippy::expect_used,
    reason = "generated manifests and packages are valid by construction"
)]

use lattice_app_package::{EXTENSION_POINTS, InstanceMode, Manifest, Package, PackageId, Runner};
use proptest::prelude::*;
use proptest::test_runner::RngSeed;

fn fixed_cases(cases: u32) -> ProptestConfig {
    ProptestConfig {
        cases,
        rng_seed: RngSeed::Fixed(0x5eed_0000_0000_0012),
        ..ProptestConfig::default()
    }
}

fn app_id() -> impl Strategy<Value = String> {
    proptest::collection::vec("[a-z0-9][a-z0-9_]{0,7}", 1..4)
        .prop_map(|segments| segments.join("."))
}

fn version() -> impl Strategy<Value = String> {
    (
        0_u64..30,
        0_u64..30,
        0_u64..30,
        prop::option::of("[a-z]{1,4}"),
        prop::option::of("[a-z0-9]{1,4}"),
    )
        .prop_map(|(major, minor, patch, pre, build)| {
            let mut text = format!("{major}.{minor}.{patch}");
            if let Some(pre) = pre {
                text.push('-');
                text.push_str(&pre);
            }
            if let Some(build) = build {
                text.push('+');
                text.push_str(&build);
            }
            text
        })
}

prop_compose! {
    fn package()(
        id in app_id(),
        version in version(),
        api_minor in 0_u64..50,
        mode in 0_u8..3,
        with_runner in any::<bool>(),
        points in proptest::sample::subsequence(EXTENSION_POINTS.to_vec(), 0..=4),
        runner in proptest::collection::vec(any::<u8>(), 0..64),
        viewer in proptest::collection::vec(any::<u8>(), 0..64),
    ) -> Package {
        let mode = [InstanceMode::Pane, InstanceMode::Project, InstanceMode::Worker][usize::from(mode)];
        let with_runner = with_runner || mode != InstanceMode::Pane;
        let (kind, runner, points) = if with_runner {
            (Runner::Wasm, Some(runner), points.into_iter().map(str::to_owned).collect())
        } else {
            (Runner::None, None, Vec::new())
        };
        let manifest = Manifest::try_new(id, &version, &format!("lattice:app@1.{api_minor}.0"), mode, kind, points)
            .expect("generated manifests are valid");
        Package::try_new(manifest, runner, viewer).expect("generated packages are valid")
    }
}

proptest! {
    #![proptest_config(fixed_cases(512))]

    #[test]
    fn encode_then_decode_roundtrips(package in package()) {
        let bytes = package.encode();
        prop_assert_eq!(Package::decode(&bytes), Ok(package.clone()));
        prop_assert_eq!(PackageId::of_bytes(&bytes), package.id());
        prop_assert_eq!(Package::decode(&bytes).map(|decoded| decoded.encode()), Ok(bytes));
    }

    #[test]
    fn decode_never_panics_on_arbitrary_bytes(bytes in proptest::collection::vec(any::<u8>(), 0..256)) {
        if let Ok(package) = Package::decode(&bytes) {
            prop_assert_eq!(package.encode(), bytes);
        }
    }

    #[test]
    fn decode_never_panics_on_mutated_packages(
        package in package(),
        index in any::<prop::sample::Index>(),
        value in any::<u8>(),
    ) {
        let mut bytes = package.encode();
        let at = index.index(bytes.len());
        bytes[at] = value;
        if let Ok(decoded) = Package::decode(&bytes) {
            prop_assert_eq!(decoded.encode(), bytes);
        }
    }

    #[test]
    fn decode_never_panics_on_damaged_tails(
        package in package(),
        cut in any::<prop::sample::Index>(),
        tail in proptest::collection::vec(any::<u8>(), 0..32),
    ) {
        let mut bytes = package.encode();
        bytes.truncate(cut.index(bytes.len() + 1));
        bytes.extend_from_slice(&tail);
        if let Ok(decoded) = Package::decode(&bytes) {
            prop_assert_eq!(decoded.encode(), bytes);
        }
    }
}
