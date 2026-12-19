use std::fmt;

/// Lowest manifest-declared `lattice:app` version accepted by a v1 host.
pub const MIN_ACCEPTED_WIT_VERSION: PackageVersion = PackageVersion::new(1, 0, 0);

/// First manifest-declared `lattice:app` version refused by a v1 host.
pub const FIRST_REJECTED_WIT_VERSION: PackageVersion = PackageVersion::new(2, 0, 0);

/// First manifest-declared `lattice:app` version using the 1.1.0 worlds.
pub const V1_1_WIT_VERSION: PackageVersion = PackageVersion::new(1, 1, 0);

/// First manifest-declared `lattice:app` version using the 1.2.0 worlds.
pub const V1_2_WIT_VERSION: PackageVersion = PackageVersion::new(1, 2, 0);

/// First manifest-declared `lattice:app` version using the 1.3.0 async worlds.
pub const V1_3_WIT_VERSION: PackageVersion = PackageVersion::new(1, 3, 0);

/// First manifest-declared `lattice:app` version using the 1.4.0 async timer
/// worlds (WR-97).
pub const V1_4_WIT_VERSION: PackageVersion = PackageVersion::new(1, 4, 0);

/// One numeric semantic version of the WIT package `lattice:app`.
///
/// The type models only the ordered numeric release core `major.minor.patch`.
/// Pre-release and build identifiers are outside this contract slice, and
/// manifest parsing is package-provisioning behavior outside this crate.
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, PartialOrd, Ord)]
pub struct PackageVersion {
    major: u64,
    minor: u64,
    patch: u64,
}

impl PackageVersion {
    /// Builds one numeric semantic version.
    pub const fn new(major: u64, minor: u64, patch: u64) -> Self {
        Self {
            major,
            minor,
            patch,
        }
    }

    /// The major release number.
    pub const fn major(self) -> u64 {
        self.major
    }

    /// The minor release number.
    pub const fn minor(self) -> u64 {
        self.minor
    }

    /// The patch release number.
    pub const fn patch(self) -> u64 {
        self.patch
    }

    /// Whether a v1 host accepts this manifest-declared version under WR-4:
    /// `>=1.0.0` and `<2.0.0`.
    pub const fn accepted_by_v1_host(self) -> bool {
        self.major == 1
    }

    /// Whether this version selects the additive 1.1.0 worlds (WR-4, WR-61):
    /// `>=1.1.0` within major 1.
    pub const fn uses_v1_1_worlds(self) -> bool {
        self.major == 1 && self.minor >= 1
    }

    /// Whether this version selects the additive 1.2.0 worlds (WR-4, WR-61):
    /// `>=1.2.0` within major 1.
    pub const fn uses_v1_2_worlds(self) -> bool {
        self.major == 1 && self.minor >= 2
    }

    /// Whether this version selects the additive 1.3.0 async worlds (WR-74):
    /// `>=1.3.0` within major 1.
    pub const fn uses_v1_3_worlds(self) -> bool {
        self.major == 1 && self.minor >= 3
    }

    /// Whether this version selects the additive 1.4.0 async timer worlds
    /// (WR-97): `>=1.4.0` within major 1.
    pub const fn uses_v1_4_worlds(self) -> bool {
        self.major == 1 && self.minor >= 4
    }
}

impl fmt::Display for PackageVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

/// One WIT world of package `lattice:app` (WR-2).
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, PartialOrd, Ord)]
pub enum World {
    /// The pure viewer world.
    Viewer,
    /// The state-owning runner world.
    Runner,
}

impl World {
    /// The exact world name in the WIT snapshot.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Viewer => "viewer",
            Self::Runner => "runner",
        }
    }

    /// Parses an exact v1 world name, or returns `None` for anything else.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "viewer" => Some(Self::Viewer),
            "runner" => Some(Self::Runner),
            _ => None,
        }
    }

    /// Export names required of every v1 component targeting this world.
    pub const fn required_exports_v1(self) -> &'static [&'static str] {
        match self {
            Self::Viewer => &["load", "render", "handle"],
            Self::Runner => &["init", "load", "intent", "state"],
        }
    }

    /// Export names required in addition from 1.1.0+ components (WA-21,
    /// WA-12).
    pub const fn required_exports_v1_1(self) -> &'static [&'static str] {
        match self {
            Self::Viewer => &["settings-changed", "query-result"],
            Self::Runner => &["state-delta", "process-event", "query"],
        }
    }

    /// Export names required of a 1.2.0 component targeting this world.
    ///
    /// Version 1.2.0 adds no export over 1.1.0 (WA-26).
    pub const fn required_exports_v1_2(self) -> &'static [&'static str] {
        match self {
            Self::Viewer => &[
                "load",
                "render",
                "handle",
                "settings-changed",
                "query-result",
            ],
            Self::Runner => &[
                "init",
                "load",
                "intent",
                "state",
                "state-delta",
                "process-event",
                "query",
            ],
        }
    }

    /// Export names required of a 1.4.0 component targeting this world.
    ///
    /// Version 1.4.0 adds `tick` to `runner` and leaves `viewer` unchanged
    /// (WA-47, WA-49).
    pub const fn required_exports_v1_4(self) -> &'static [&'static str] {
        match self {
            Self::Viewer => &[
                "load",
                "render",
                "handle",
                "settings-changed",
                "query-result",
            ],
            Self::Runner => &[
                "init",
                "load",
                "intent",
                "tick",
                "state",
                "state-delta",
                "process-event",
                "query",
            ],
        }
    }

    /// All exports required for `version` under WR-4.
    pub const fn required_exports_for(self, version: PackageVersion) -> &'static [&'static str] {
        if version.uses_v1_4_worlds() {
            self.required_exports_v1_4()
        } else if version.uses_v1_2_worlds() {
            self.required_exports_v1_2()
        } else if version.uses_v1_1_worlds() {
            match self {
                Self::Viewer => &[
                    "load",
                    "render",
                    "handle",
                    "settings-changed",
                    "query-result",
                ],
                Self::Runner => &[
                    "init",
                    "load",
                    "intent",
                    "state",
                    "state-delta",
                    "process-event",
                    "query",
                ],
            }
        } else {
            self.required_exports_v1()
        }
    }
}

/// Typed WIT render-environment record of WA-6 and FC-30.
///
/// Construction is unchecked because this is a boundary representation. Use
/// [`crate::validate_render_env`] before relying on the ID-25 references.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RenderEnv {
    /// ID-25 identity of the instance being rendered.
    pub instance: String,
    /// Optional ID-25 project binding of the instance being rendered.
    pub project: Option<String>,
    /// Optional ID-25 instance in the deck-local focus context.
    pub focused_instance: Option<String>,
    /// Optional ID-25 project in the deck-local focus context.
    pub focused_project: Option<String>,
}

/// Typed WIT action returned by viewer `handle`.
///
/// Construction is unchecked because this is a boundary representation. Use
/// [`crate::validate_actions`] before dispatching the actions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Action {
    /// Final `<action>` method segment only, never the full wire method.
    pub method: String,
    /// App-owned opaque payload bytes.
    pub payload: Vec<u8>,
}

/// Stable WASM guest failure class of WR-26.
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, PartialOrd, Ord)]
pub enum FailureClass {
    /// Guest trapped or exhausted memory, fuel, or time.
    Trap,
    /// Instance is dead and refuses further calls until reloaded.
    Dead,
    /// Bytes fail contract validation.
    InvalidEncoding,
    /// Guest returned a declared error string.
    AppError,
}

impl FailureClass {
    /// The exact stable failure-class string of the runtime spec.
    pub const fn code(self) -> &'static str {
        match self {
            Self::Trap => "trap",
            Self::Dead => "dead",
            Self::InvalidEncoding => "invalid-encoding",
            Self::AppError => "app-error",
        }
    }
}
