//! Deck-wide viewer sources: embedded packages, the deck cache, app state
//! schemas, and compiled viewers (PP-22, PP-46, PP-58..65).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Duration;

use lattice_app_package::{Package, PackageId};
use lattice_deck_bridge::ViewerFactory;
use lattice_sync_state::Registry;

use crate::task::DeckTask;

/// Compiles one verified viewer module into a factory; `None` when the
/// module does not compile (PP-61).
pub type CompileViewer = Box<dyn Fn(&[u8]) -> Option<Arc<dyn ViewerFactory>>>;

/// Returns a future that resolves once `duration` has passed; it bounds one
/// viewer fetch (PP-68). The executor that runs [`DeckTask`]s must drive it.
pub type FetchTimer = Box<dyn Fn(Duration) -> DeckTask>;

/// State schema of one application's instance-state stream family, which
/// the deck knows from the application's spec (ID-27, ID-29).
///
/// `registry` is a constructor so every replica owns an independent schema
/// registry, as in the worker's app package.
#[derive(Clone, Copy)]
pub struct AppSchema {
    /// Schema version of the app's instance-state stream family (ID-27).
    pub schema_version: u32,
    /// Constructor of the instance-state schema registry.
    pub registry: fn() -> Registry,
}

/// One ready viewer: a factory plus the state schema its replica needs.
#[derive(Clone)]
pub struct DeckViewer {
    /// Factory of independent viewer component instances.
    pub factory: Arc<dyn ViewerFactory>,
    /// Schema version of the app's instance-state stream family (ID-27).
    pub schema_version: u32,
    /// Constructor of the instance-state schema registry.
    pub registry: fn() -> Registry,
}

impl DeckViewer {
    /// The state schema half of this viewer.
    pub(crate) const fn schema(&self) -> AppSchema {
        AppSchema {
            schema_version: self.schema_version,
            registry: self.registry,
        }
    }
}

/// Where the viewer of one package stands.
pub(crate) enum Lookup {
    /// A viewer is ready to attach.
    Ready(DeckViewer),
    /// The deck holds no bytes of the package; fetch it (PP-49).
    Missing,
    /// The package cannot provide a viewer for this record (PP-59..61).
    Unavailable,
}

/// A compiled viewer and the application id its package declares.
struct Compiled {
    app: String,
    viewer: DeckViewer,
}

/// The deck's viewer sources, selected by package identifier (PP-46).
///
/// It outlives one worker connection: a session borrows it through
/// `DeckSession::new` and hands it back through `DeckSession::into_viewers`,
/// so a package fetched once is never fetched again (PP-65).
pub struct ViewerPackages {
    compile: CompileViewer,
    timer: FetchTimer,
    schemas: BTreeMap<String, AppSchema>,
    /// Built-in packages, the only ones offered in `pkg.inventory` (PP-58).
    embedded: BTreeSet<PackageId>,
    /// Verified bytes of embedded and cached packages (PP-63).
    packages: BTreeMap<PackageId, Package>,
    compiled: BTreeMap<PackageId, Compiled>,
    /// Packages whose viewer module failed to compile (PP-61).
    broken: BTreeSet<PackageId>,
}

impl ViewerPackages {
    /// Empty sources that compile viewers with `compile` and bound fetches
    /// with `timer`.
    pub fn new(compile: CompileViewer, timer: FetchTimer) -> Self {
        Self {
            compile,
            timer,
            schemas: BTreeMap::new(),
            embedded: BTreeSet::new(),
            packages: BTreeMap::new(),
            compiled: BTreeMap::new(),
            broken: BTreeSet::new(),
        }
    }

    /// Records the state schema of `app_id` (ID-29); a record of an app
    /// without one renders the unavailable placeholder (PP-60).
    pub fn register_schema(&mut self, app_id: impl Into<String>, schema: AppSchema) {
        self.schemas.insert(app_id.into(), schema);
    }

    /// Embeds one built-in package (PP-22): offered in `pkg.inventory`
    /// (PP-12, PP-58) and resolved without a fetch.
    pub fn embed(&mut self, package: Package) {
        let id = package.id();
        self.embedded.insert(id);
        self.packages.insert(id, package);
    }

    /// Adds a ready viewer for `package` of application `app_id`.
    ///
    /// The deck holds no bytes for it, so it is never offered in
    /// `pkg.inventory`.
    pub fn register_viewer(
        &mut self,
        package: PackageId,
        app_id: impl Into<String>,
        viewer: DeckViewer,
    ) {
        let app = app_id.into();
        self.compiled.insert(package, Compiled { app, viewer });
    }

    /// Whether the deck cache holds `id`: fetched and verified, not embedded
    /// (PP-63).
    pub fn is_cached(&self, id: &PackageId) -> bool {
        self.packages.contains_key(id) && !self.embedded.contains(id)
    }

    /// The embedded package identifiers, in identifier order (PP-58).
    pub(crate) fn embedded(&self) -> Vec<PackageId> {
        self.embedded.iter().copied().collect()
    }

    /// One fetch deadline timer (PP-68).
    pub(crate) fn timer(&self, duration: Duration) -> DeckTask {
        (self.timer)(duration)
    }

    /// Stores one fetched package that passed PKR-12 in the deck cache
    /// (PP-63).
    pub(crate) fn install(&mut self, package: Package) {
        self.packages.entry(package.id()).or_insert(package);
    }

    /// Resolves the viewer of `package` for a record of application `app`.
    pub(crate) fn lookup(&mut self, app: &str, package: &PackageId) -> Lookup {
        if let Some(compiled) = self.compiled.get(package) {
            return if compiled.app == app {
                Lookup::Ready(compiled.viewer.clone())
            } else {
                Lookup::Unavailable
            };
        }
        let Some(schema) = self.schemas.get(app).copied() else {
            return Lookup::Unavailable;
        };
        let Some(bytes) = self.packages.get(package) else {
            return Lookup::Missing;
        };
        if bytes.manifest().id() != app || self.broken.contains(package) {
            return Lookup::Unavailable;
        }
        let Some(factory) = (self.compile)(bytes.viewer()) else {
            self.broken.insert(*package);
            return Lookup::Unavailable;
        };
        let viewer = DeckViewer {
            factory,
            schema_version: schema.schema_version,
            registry: schema.registry,
        };
        let compiled = Compiled {
            app: app.to_owned(),
            viewer: viewer.clone(),
        };
        self.compiled.insert(*package, compiled);
        Lookup::Ready(viewer)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use lattice_app_package::{Package, PackageId};
    use lattice_deck_bridge::ViewerFactory;
    use lattice_demo_package::{APP_ID, PACKAGE_BYTES, SCHEMA_VERSION, demo_registry};
    use lattice_wasm_engine::{EngineLimits, WasmEngine};

    use super::{AppSchema, CompileViewer, Lookup, ViewerPackages};

    const OTHER_APP: &str = "dev.lattice.other";

    fn schema() -> AppSchema {
        AppSchema {
            schema_version: SCHEMA_VERSION,
            registry: demo_registry,
        }
    }

    fn engine_compile() -> CompileViewer {
        let engine = WasmEngine::new(EngineLimits::default()).expect("engine");
        Box::new(move |module| {
            let viewer = engine.compile_viewer(module).ok()?;
            Some(Arc::new(viewer) as Arc<dyn ViewerFactory>)
        })
    }

    fn viewers(compile: CompileViewer) -> ViewerPackages {
        let mut viewers =
            ViewerPackages::new(compile, Box::new(|_| Box::pin(std::future::pending())));
        viewers.register_schema(APP_ID, schema());
        viewers.register_schema(OTHER_APP, schema());
        viewers
    }

    fn demo() -> Package {
        Package::decode(PACKAGE_BYTES).expect("committed demo package")
    }

    fn outcome(lookup: &Lookup) -> &'static str {
        match lookup {
            Lookup::Ready(_) => "ready",
            Lookup::Missing => "missing",
            Lookup::Unavailable => "unavailable",
        }
    }

    #[test]
    fn lookup_follows_the_viewer_resolution_table() {
        let id = demo().id();
        let mut sources = viewers(engine_compile());
        assert_eq!(
            outcome(&sources.lookup(APP_ID, &id)),
            "missing",
            "case=pp-49"
        );
        sources.embed(demo());
        let cases = [
            ("pp-59-app-mismatch", OTHER_APP, "unavailable"),
            ("pp-60-unknown-schema", "dev.lattice.unknown", "unavailable"),
            ("pp-46-embedded", APP_ID, "ready"),
            ("pp-46-compiled-again", APP_ID, "ready"),
            ("pp-59-compiled-mismatch", OTHER_APP, "unavailable"),
        ];
        for (name, app, want) in cases {
            assert_eq!(outcome(&sources.lookup(app, &id)), want, "case={name}");
        }
    }

    #[test]
    fn a_viewer_that_fails_to_compile_is_unavailable_pp_61() {
        let mut sources = viewers(Box::new(|_| None));
        sources.embed(demo());
        let id = demo().id();
        assert_eq!(
            outcome(&sources.lookup(APP_ID, &id)),
            "unavailable",
            "case=first"
        );
        assert_eq!(
            outcome(&sources.lookup(APP_ID, &id)),
            "unavailable",
            "case=again"
        );
    }

    #[test]
    fn only_embedded_packages_are_offered_pp_58_pp_63() {
        let mut sources = viewers(engine_compile());
        let fetched = demo();
        let id = fetched.id();
        sources.install(fetched);
        assert!(sources.is_cached(&id), "case=cached");
        assert_eq!(
            sources.embedded(),
            Vec::<PackageId>::new(),
            "case=not-offered"
        );
        assert_eq!(outcome(&sources.lookup(APP_ID, &id)), "ready", "case=pp-65");
        let mut embedding = viewers(engine_compile());
        embedding.embed(demo());
        assert!(!embedding.is_cached(&id), "case=embedded-not-cached");
        assert_eq!(embedding.embedded(), [id], "case=offered");
    }
}
