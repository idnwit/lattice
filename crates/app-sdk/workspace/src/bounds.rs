//! Stream-specific bounds of the bounds tables of
//! `docs/specs/app_sdk/11-instance-directory.md` and
//! `docs/specs/app_sdk/14-workspace.md`. Each value is the crate's chosen
//! `code const`; generic tree bounds such as `MAX_STRING_BYTES` stay owned
//! by `lattice-sync-state` and apply on top.

/// Max entries in the `/instances` directory map (`IDIR_MAX_INSTANCES`).
///
/// 256 concurrent instances is far beyond what one worker hosts for one
/// engineer while keeping one directory snapshot small.
pub const IDIR_MAX_INSTANCES: usize = 256;

/// Max bytes of the `app` field (`IDIR_MAX_APP_BYTES`).
///
/// Application ids are spec-owned identifiers, not user data; 128 bytes
/// matches the type-name bound style of sync state.
pub const IDIR_MAX_APP_BYTES: usize = 128;

/// Max bytes of the `package` field (`IDIR_MAX_PACKAGE_BYTES`).
///
/// Package identifiers are opaque worker-chosen strings such as content
/// hashes or namespaced coordinates; 256 bytes covers either with
/// headroom.
pub const IDIR_MAX_PACKAGE_BYTES: usize = 256;

/// Max bytes of the `params` field (`IDIR_MAX_PARAMS_BYTES`).
///
/// In schema version 1 `params` is always empty (ID-30); the bound is
/// fixed now so later schema versions can define a non-empty encoding
/// without renegotiating worst-case record size.
pub const IDIR_MAX_PARAMS_BYTES: usize = 1024;

/// Max entries in `extension_points` (`IDIR_MAX_EXTENSION_POINTS`).
///
/// Extension points are manifest-declared names; 64 per instance is
/// generous for any one app.
pub const IDIR_MAX_EXTENSION_POINTS: usize = 64;

/// Max sessions in one workspace (`WSPC_MAX_SESSIONS`).
pub const WSPC_MAX_SESSIONS: usize = 64;

/// Max tabs per session (`WSPC_MAX_TABS`).
pub const WSPC_MAX_TABS: usize = 64;

/// Max placements per tab (`WSPC_MAX_PLACEMENTS`).
///
/// The first layout model is a flat ordered list; 64 visible panes in one
/// tab is far beyond a usable layout.
pub const WSPC_MAX_PLACEMENTS: usize = 64;

/// Max bytes of any `title` (`WSPC_MAX_TITLE_BYTES`).
pub const WSPC_MAX_TITLE_BYTES: usize = 256;

/// Max bytes of any `id` or `instance` (`WSPC_MAX_ID_BYTES`).
///
/// At least 32 so it covers the iid encoding of ID-25 (WSPC-28); 64 gives
/// worker-allocated opaque ids one encoding-generation of headroom.
pub const WSPC_MAX_ID_BYTES: usize = 64;

/// Max bytes of `surface` (`WSPC_MAX_SURFACE_BYTES`).
///
/// Surface names are spec-owned identifiers; `main` is the only value of
/// schema version 1 (WSPC-7).
pub const WSPC_MAX_SURFACE_BYTES: usize = 32;
