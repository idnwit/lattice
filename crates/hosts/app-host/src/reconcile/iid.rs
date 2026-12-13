//! Instance id allocation: ID-36 scoped derivation and random pane ids.

use lattice_app_package::InstanceMode;
use lattice_workspace::InstanceId;

use super::ProjectId;

/// Domain separator of ID-36.
const IID_DOMAIN: &[u8] = b"lattice.iid.v1";

/// Bytes of id named by one `iid` (ID-25: 128 bits).
const IID_BYTES: usize = 16;

/// The scoped `iid` of ID-36 for one mode, application id, and project.
///
/// The scope key is the 16 raw bytes the project id names in project mode
/// and empty in worker mode (`project` is `None`). The id is stable across package update and restart (ID-35)
/// because no package or time input enters the hash (IM-5).
pub fn scoped_iid(mode: InstanceMode, app_id: &str, project: Option<&ProjectId>) -> InstanceId {
    let scope_key = project.map(ProjectId::to_bytes);
    let scope_key: &[u8] = scope_key.as_ref().map_or(&[], |bytes| bytes.as_slice());
    let mut hasher = blake3::Hasher::new();
    hasher.update(IID_DOMAIN);
    hasher.update(&[mode_tag(mode)]);
    hasher.update(&length_prefix(app_id.as_bytes()));
    hasher.update(app_id.as_bytes());
    hasher.update(&length_prefix(scope_key));
    hasher.update(scope_key);
    let hash = hasher.finalize();
    let mut bytes = [0_u8; IID_BYTES];
    for (byte, hashed) in bytes.iter_mut().zip(hash.as_bytes()) {
        *byte = *hashed;
    }
    pane_iid(bytes)
}

/// The `iid` encoding of 128 bits drawn from an injected random source.
#[expect(
    clippy::expect_used,
    reason = "16 bytes always encode as 32 lowercase hexadecimal characters, so ID-25 validation is total"
)]
pub fn pane_iid(bytes: [u8; IID_BYTES]) -> InstanceId {
    let text: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    InstanceId::new(&text).expect("32 lowercase hexadecimal characters")
}

/// The MF-9 encoding tag of an instance mode.
const fn mode_tag(mode: InstanceMode) -> u8 {
    match mode {
        InstanceMode::Pane => 0,
        InstanceMode::Project => 1,
        InstanceMode::Worker => 2,
    }
}

/// The u32-LE length prefix of ID-36.
///
/// Application ids are bounded by `IDIR_MAX_APP_BYTES` and scope keys by
/// 16 bytes, so the length always fits; saturation is unreachable.
fn length_prefix(bytes: &[u8]) -> [u8; 4] {
    u32::try_from(bytes.len()).unwrap_or(u32::MAX).to_le_bytes()
}
