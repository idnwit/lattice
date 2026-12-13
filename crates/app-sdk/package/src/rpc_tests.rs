//! Byte-exact `pkg` payloads of `docs/specs/app_sdk/12-package-rpc.md`.

use lattice_rpc::MAX_FRAME_LEN;

use crate::{
    GetRequest, GetResponse, InventoryRequest, InventoryResponse, MAX_PACKAGE_BYTES, METHOD_GET,
    METHOD_INVENTORY, PKG_MAX_INVENTORY, PackageId, PkgCodecError, PkgError, decode_canonical,
    encode_canonical,
};

fn id(seed: u8) -> PackageId {
    PackageId::of_bytes(&[seed])
}

#[test]
fn method_names_are_exact() {
    assert_eq!(METHOD_INVENTORY, "pkg.inventory");
    assert_eq!(METHOD_GET, "pkg.get");
}

// PKR-9: variant order is normative byte-for-byte.
#[test]
fn pkg_error_variants_encode_in_table_order() {
    let variants = [
        PkgError::UnknownPackage,
        PkgError::InvalidRequest,
        PkgError::CacheFull,
    ];
    for (index, error) in variants.into_iter().enumerate() {
        assert_eq!(
            encode_canonical(&error),
            [u8::try_from(index).expect("small")],
            "case={error:?}"
        );
    }
}

// PKR-2: request records encode fields in table order.
#[test]
fn request_records_have_golden_bytes() {
    let inventory = InventoryRequest {
        packages: vec!["a".to_owned(), "bc".to_owned()],
    };
    assert_eq!(
        encode_canonical(&inventory),
        [2, 1, b'a', 2, b'b', b'c'],
        "case=inventory"
    );
    let get = GetRequest {
        id: "xy".to_owned(),
    };
    assert_eq!(encode_canonical(&get), [2, b'x', b'y'], "case=get");
}

// PKR-3, PKR-6: `ok` is variant 0, `error` variant 1 carrying `PkgError`;
// the inventory `ok` has no bytes after its tag.
#[test]
fn response_enums_have_golden_bytes() {
    let cases: [(&str, Vec<u8>, &[u8]); 4] = [
        (
            "inventory-ok",
            encode_canonical(&InventoryResponse::Ok),
            &[0],
        ),
        (
            "inventory-error",
            encode_canonical(&InventoryResponse::Error(PkgError::CacheFull)),
            &[1, 2],
        ),
        (
            "get-ok",
            encode_canonical(&GetResponse::Ok(vec![7, 8])),
            &[0, 2, 7, 8],
        ),
        (
            "get-error",
            encode_canonical(&GetResponse::Error(PkgError::UnknownPackage)),
            &[1, 0],
        ),
    ];
    for (name, got, want) in cases {
        assert_eq!(got, want, "case={name}");
    }
}

// PKR-1, PKR-8: only canonical postcard decodes.
#[test]
fn non_canonical_payloads_fail_to_decode() {
    let cases: [(&str, &[u8]); 5] = [
        ("trailing", &[1, b'a', 0]),
        ("non-minimal-varint", &[0x81, 0x00, b'a']),
        ("truncated", &[2, b'a']),
        ("bad-utf8", &[1, 0xff]),
        ("empty", &[]),
    ];
    for (name, bytes) in cases {
        assert_eq!(
            decode_canonical::<GetRequest>(bytes),
            Err(PkgCodecError::Decode),
            "case={name}"
        );
    }
    assert_eq!(
        decode_canonical::<GetResponse>(&[2]),
        Err(PkgCodecError::Decode),
        "case=unknown-variant"
    );
    assert_eq!(
        decode_canonical::<GetRequest>(&[1, b'a']),
        Ok(GetRequest { id: "a".to_owned() }),
        "case=canonical"
    );
}

// PKR-4: every id is a PP-2 package identifier.
#[test]
fn requests_with_invalid_ids_are_invalid_requests() {
    let upper = id(1).to_string().to_uppercase();
    let short = "ab".to_owned();
    for (name, text) in [("upper", upper), ("short", short)] {
        let get = GetRequest { id: text.clone() };
        assert_eq!(get.validate(), Err(PkgError::InvalidRequest), "case={name}");
        let inventory = InventoryRequest {
            packages: vec![id(2).to_string(), text],
        };
        assert_eq!(
            inventory.validate(),
            Err(PkgError::InvalidRequest),
            "case=inventory-{name}"
        );
    }
}

// PKR-5: at most `PKG_MAX_INVENTORY` entries.
#[test]
fn inventory_over_the_bound_is_an_invalid_request() {
    let at_bound: Vec<PackageId> = (0..PKG_MAX_INVENTORY)
        .map(|n| PackageId::of_bytes(&n.to_le_bytes()))
        .collect();
    let request = InventoryRequest::of(&at_bound);
    assert_eq!(request.validate(), Ok(at_bound.clone()), "case=at-bound");
    let mut over = request;
    over.packages.push(id(0).to_string());
    assert_eq!(over.validate(), Err(PkgError::InvalidRequest), "case=over");
}

#[test]
fn valid_requests_roundtrip_their_ids() {
    let ids = [id(1), id(2), id(1)];
    let inventory = InventoryRequest::of(&ids);
    assert_eq!(inventory.validate(), Ok(ids.to_vec()), "case=inventory");
    let get = GetRequest::of(&id(3));
    assert_eq!(get.validate(), Ok(id(3)), "case=get");
    let bytes = encode_canonical(&inventory);
    assert_eq!(decode_canonical(&bytes), Ok(inventory), "case=roundtrip");
}

// PKR-13 and PKR-14, through the real encoder rather than the size formula.
#[test]
fn largest_payloads_fit_one_frame() {
    let response = encode_canonical(&GetResponse::Ok(vec![0; MAX_PACKAGE_BYTES]));
    assert!(response.len() <= MAX_FRAME_LEN, "case=get-ok");
    let ids: Vec<PackageId> = (0..PKG_MAX_INVENTORY)
        .map(|n| PackageId::of_bytes(&n.to_le_bytes()))
        .collect();
    let request = encode_canonical(&InventoryRequest::of(&ids));
    assert!(request.len() <= MAX_FRAME_LEN, "case=inventory");
}

#[test]
fn codec_error_code_is_stable() {
    assert_eq!(PkgCodecError::Decode.code(), "pkg_rpc.decode");
}

// PKR-19: the length prefix alone decides an over-bound inventory.
#[test]
fn an_over_bound_length_prefix_is_rejected_before_decoding() {
    let at_bound = encode_canonical(&InventoryRequest::of(&[id(1)]));
    assert_eq!(InventoryRequest::precheck(&at_bound), Ok(()), "case=small");
    let mut over = encode_canonical(&(PKG_MAX_INVENTORY + 1));
    over.extend([1, b'a']);
    assert_eq!(
        InventoryRequest::precheck(&over),
        Err(PkgError::InvalidRequest),
        "case=over-prefix-garbage-entries"
    );
    let huge = encode_canonical(&u64::MAX);
    assert_eq!(
        InventoryRequest::precheck(&huge),
        Err(PkgError::InvalidRequest),
        "case=huge"
    );
    assert_eq!(
        InventoryRequest::precheck(&[]),
        Ok(()),
        "case=empty-left-to-decode"
    );
    let exact = encode_canonical(&PKG_MAX_INVENTORY);
    assert_eq!(
        InventoryRequest::precheck(&exact),
        Ok(()),
        "case=exact-bound"
    );
}

// PKR-20: the deadline carries one largest package at 64 KiB/s.
const _: () = assert!(
    (crate::MAX_PACKAGE_BYTES as u64).div_ceil(64 * 1024) <= crate::PKG_FETCH_DEADLINE.as_secs()
);
