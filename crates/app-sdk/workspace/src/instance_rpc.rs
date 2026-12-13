//! Canonical postcard payloads of the `instance` RPC namespace exactly per
//! `docs/specs/app_sdk/00-instance-rpc.md`.
//!
//! Request records encode fields in table order (IR-2). Every method
//! response is a method-specific enum with variant `0 = ok` carrying the
//! method's ok payload and variant `1 = error` carrying [`InstanceError`]
//! (IR-7); variant indices are append-only and never recycle (IR-8). The
//! check order of IR-20 and the close semantics are worker-owner behavior
//! and live outside this crate. Payloads use [`crate::encode_canonical`] and
//! [`crate::decode_canonical`].

use serde::{Deserialize, Serialize};

/// Method name of pane-mode instance creation: request
/// [`InstanceCreateRequest`], response [`InstanceCreateResponse`].
pub const METHOD_INSTANCE_CREATE: &str = "instance.create";

/// Method name of pane-mode instance close: request
/// [`InstanceCloseRequest`], response [`InstanceCloseResponse`].
pub const METHOD_INSTANCE_CLOSE: &str = "instance.close";

/// Request of `instance.create` (IR-2).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstanceCreateRequest {
    /// Application id (IR-4).
    pub app: String,
    /// Project id the new instance binds (IR-6).
    pub project: String,
}

/// Request of `instance.close` (IR-2).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstanceCloseRequest {
    /// Instance id in the encoding of ID-25 (IR-5).
    pub iid: String,
}

/// Response of `instance.create`; variant order is normative and
/// append-only (IR-7, IR-8).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum InstanceCreateResponse {
    /// The new instance id in the encoding of ID-25.
    Ok(String),
    /// Application-level rejection.
    Error(InstanceError),
}

/// Response of `instance.close`; variant order is normative and
/// append-only (IR-7, IR-8). The `ok` payload is unit with no bytes after
/// the variant tag.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum InstanceCloseResponse {
    /// Close committed; the record shows phase `closing` (IR-16).
    Ok,
    /// Application-level rejection.
    Error(InstanceError),
}

/// Application error of every instance method (IR-10). Variant order is
/// normative byte-for-byte and append-only: `0 = unknown_app`,
/// `1 = unknown_instance`, `2 = not_pane_mode`, `3 = limit_reached`,
/// `4 = unknown_project`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum InstanceError {
    /// The worker has no selected package for `app`.
    UnknownApp,
    /// `iid` violates ID-25 or names no present `/instances` record.
    UnknownInstance,
    /// `app` or the instance of `iid` uses a scoped mode.
    NotPaneMode,
    /// The directory already holds `IDIR_MAX_INSTANCES` records.
    LimitReached,
    /// `project` names no record in the worker's project set.
    UnknownProject,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{RpcCodecError, decode_canonical, encode_canonical};

    #[test]
    fn ir10_instance_error_variant_indices_have_golden_bytes() {
        let variants = [
            InstanceError::UnknownApp,
            InstanceError::UnknownInstance,
            InstanceError::NotPaneMode,
            InstanceError::LimitReached,
            InstanceError::UnknownProject,
        ];
        for (index, error) in variants.into_iter().enumerate() {
            assert_eq!(encode_canonical(&error), [index as u8], "index={index}");
        }
    }

    #[test]
    fn ir2_request_records_encode_fields_in_table_order() {
        let create = InstanceCreateRequest {
            app: "a".to_owned(),
            project: "p".to_owned(),
        };
        assert_eq!(encode_canonical(&create), [1, b'a', 1, b'p']);
        let close = InstanceCloseRequest {
            iid: "i".to_owned(),
        };
        assert_eq!(encode_canonical(&close), [1, b'i']);
    }

    #[test]
    fn ir7_response_enums_have_golden_bytes() {
        let ok = InstanceCreateResponse::Ok("i".to_owned());
        assert_eq!(encode_canonical(&ok), [0, 1, b'i']);
        let refused = InstanceCreateResponse::Error(InstanceError::UnknownProject);
        assert_eq!(encode_canonical(&refused), [1, 4]);
        // Close ok is unit: no bytes after the variant tag.
        assert_eq!(encode_canonical(&InstanceCloseResponse::Ok), [0]);
        let refused = InstanceCloseResponse::Error(InstanceError::NotPaneMode);
        assert_eq!(encode_canonical(&refused), [1, 2]);
    }

    #[test]
    fn method_names_are_exact() {
        assert_eq!(METHOD_INSTANCE_CREATE, "instance.create");
        assert_eq!(METHOD_INSTANCE_CLOSE, "instance.close");
    }

    #[test]
    fn ir9_decode_rejects_trailing_and_unknown_variants() {
        let mut bytes = encode_canonical(&InstanceCloseRequest {
            iid: "i".to_owned(),
        });
        let decoded = decode_canonical::<InstanceCloseRequest>(&bytes);
        assert_eq!(decoded.map(|request| request.iid), Ok("i".to_owned()));
        bytes.push(0);
        assert_eq!(
            decode_canonical::<InstanceCloseRequest>(&bytes),
            Err(RpcCodecError::Decode)
        );
        assert_eq!(
            decode_canonical::<InstanceCloseResponse>(&[2]),
            Err(RpcCodecError::Decode)
        );
        assert_eq!(
            decode_canonical::<InstanceError>(&[5]),
            Err(RpcCodecError::Decode)
        );
    }
}
