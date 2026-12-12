//! Stream-name helpers of ID-1, ID-19, and WSPC-1.

use crate::id::InstanceId;

/// The worker's single instance-directory stream name (ID-1).
pub const INSTANCES_STREAM: &str = "/instances";

/// The worker's single workspace stream name (WSPC-1).
pub const WORKSPACE_STREAM: &str = "/workspace";

/// The instance state stream name of ID-19: `/instances/<iid>/state`.
///
/// An [`InstanceId`] is valid lowercase hex by construction and every
/// literal segment satisfies SP-84, so the produced name always satisfies
/// the stream-name rules of sync (SP-83, SP-84, SP-85).
pub fn instance_state_stream_name(iid: &InstanceId) -> String {
    format!("/instances/{iid}/state")
}
