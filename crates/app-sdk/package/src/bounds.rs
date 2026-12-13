//! Package byte and cache bounds of the constants tables of
//! `docs/specs/app_sdk/12-package-rpc.md` and
//! `docs/specs/app_sdk/12-package-provisioning.md`. Each value is the
//! crate's chosen `code const`. The crate tests assert the cross-bound
//! rules PP-39, PP-40, PKR-13, PKR-14, and PKR-20 at compile time.

use std::time::Duration;

/// Largest canonical package byte sequence (`MAX_PACKAGE_BYTES`, PKR-15).
///
/// 1023 KiB leaves room for the `pkg.get` `ok` variant tag and the
/// three-byte list length varint inside one 1 MiB RPC frame (PKR-13); the
/// crate tests assert that against `MAX_FRAME_LEN`.
pub const MAX_PACKAGE_BYTES: usize = 1_047_552;

/// Largest `packages` list of one `pkg.inventory` request
/// (`PKG_MAX_INVENTORY`, PKR-5).
///
/// One deck embeds a handful of built-in packages; 256 entries of 65
/// encoded bytes each stay far below one frame (PKR-14).
pub const PKG_MAX_INVENTORY: usize = 256;

/// Largest number of packages in one worker cache
/// (`PKG_MAX_CACHED_PACKAGES`, PP-41).
///
/// Four full inventories, because v1 never evicts (PP-38) and each deck
/// release adds new package ids.
pub const PKG_MAX_CACHED_PACKAGES: usize = 1024;

/// Largest total canonical package bytes in one worker cache
/// (`PKG_MAX_CACHE_BYTES`, PP-41).
pub const PKG_MAX_CACHE_BYTES: usize = 256 * 1024 * 1024;

/// Longest wait for the response of one worker `pkg.get`
/// (`PKG_FETCH_DEADLINE`, PKR-17): 30 s.
///
/// One `MAX_PACKAGE_BYTES` response takes 16 s at 64 KiB/s (PKR-20); the
/// rest is margin for relay paths.
pub const PKG_FETCH_DEADLINE: Duration = Duration::from_secs(30);
