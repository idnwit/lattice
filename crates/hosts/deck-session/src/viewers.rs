//! Deck-wide viewer sources: embedded packages, the bounded deck cache, app
//! state schemas, and compiled viewers (PP-22, PP-46, PP-58..65, PP-70..73).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Duration;

use lattice_app_package::{
    MAX_PACKAGE_BYTES, Manifest, Package, PackageId, SettingValue, SettingsSnapshot,
};
use lattice_deck_bridge::ViewerFactory;
use lattice_sync_state::Registry;
use tokio::sync::oneshot;

use crate::serve::DeckPackages;
use crate::task::DeckTask;

/// Largest number of fetched packages in one deck cache, and of missing
/// packages one worker connection tracks (`DECK_MAX_CACHED_PACKAGES`,
/// PP-71, PP-77).
pub const DECK_MAX_CACHED_PACKAGES: usize = 64;

/// Largest total canonical bytes of fetched packages in one deck cache
/// (`DECK_MAX_CACHE_BYTES`, PP-71).
pub const DECK_MAX_CACHE_BYTES: usize = 32 * 1024 * 1024;

// PP-73: one largest package always fits an empty deck cache.
const _: () = assert!(DECK_MAX_CACHE_BYTES >= MAX_PACKAGE_BYTES);

/// A compiled viewer that may cross from the compile task to the owner.
pub type SendViewerFactory = Arc<dyn ViewerFactory + Send + Sync>;

/// Compiles one verified viewer module into a factory; `None` when the
/// module does not compile (PP-61).
///
/// The closure receives the viewer module, its package manifest, and
/// `built_in_trusted`: `true` only when the package is one of the deck's
/// embedded built-ins, the sole capability grant source (WR-68, EF-27). The
/// session calls it inside a [`DeckTask`], never inside `pump`, so the
/// host's executor decides where compiles run (PP-76).
pub type CompileViewer =
    Arc<dyn Fn(&[u8], &Manifest, bool) -> Option<SendViewerFactory> + Send + Sync>;

/// Returns a future that resolves once `duration` has passed; it bounds one
/// viewer fetch (PP-68). The executor that runs [`DeckTask`]s must drive it,
/// and dropping it early may release its timer.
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
    /// The bytes are here and match the record; compile them (PP-76).
    Compile,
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
/// It outlives one worker connection: the host owns it across sessions, so
/// a package fetched once is never fetched again (PP-65). Every map is
/// bounded: the cache by PP-71, compiled viewers and compile failures by
/// the embedded, cached, and registered packages they belong to.
pub struct ViewerPackages {
    compile: CompileViewer,
    timer: FetchTimer,
    schemas: BTreeMap<String, AppSchema>,
    /// Built-in packages, the only ones offered and served (PP-58, PP-74).
    embedded: DeckPackages,
    /// Fetched packages that passed PKR-12 and PP-70 (PP-63).
    cache: BTreeMap<PackageId, Package>,
    /// Canonical bytes held by `cache`.
    cache_bytes: usize,
    compiled: BTreeMap<PackageId, Compiled>,
    /// Packages whose viewer module failed to compile (PP-61).
    broken: BTreeSet<PackageId>,
    /// Deck-local setting overrides by application and setting name (ST-35).
    overrides: BTreeMap<String, BTreeMap<String, SettingValue>>,
}

impl ViewerPackages {
    /// Sources over the `embedded` packages that compile viewers with
    /// `compile` and bound fetches with `timer`.
    pub fn new(compile: CompileViewer, timer: FetchTimer, embedded: DeckPackages) -> Self {
        Self {
            compile,
            timer,
            schemas: BTreeMap::new(),
            embedded,
            cache: BTreeMap::new(),
            cache_bytes: 0,
            compiled: BTreeMap::new(),
            broken: BTreeSet::new(),
            overrides: BTreeMap::new(),
        }
    }

    /// Records the state schema of `app_id` (ID-29); a record of an app
    /// without one renders the unavailable placeholder (PP-60).
    pub fn register_schema(&mut self, app_id: impl Into<String>, schema: AppSchema) {
        self.schemas.insert(app_id.into(), schema);
    }

    /// Replaces the deck-local setting overrides of `app_id` (ST-35).
    ///
    /// Viewers attached later start with them;
    /// [`DeckSession::settings_changed`](crate::DeckSession::settings_changed)
    /// tells the attached ones.
    pub fn set_overrides(
        &mut self,
        app_id: impl Into<String>,
        overrides: BTreeMap<String, SettingValue>,
    ) {
        self.overrides.insert(app_id.into(), overrides);
    }

    /// The settings of a viewer of `package`, resolved against what that
    /// package declares (ST-47); `None` when the deck set no override of its
    /// application or holds no bytes of it.
    pub(crate) fn settings_snapshot(&self, package: &PackageId) -> Option<Vec<u8>> {
        let manifest = self.package(package)?.manifest();
        let overrides = self.overrides.get(manifest.id())?;
        let snapshot = SettingsSnapshot::resolve(manifest.settings(), overrides).ok()?;
        Some(snapshot.encode())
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
        self.cache.contains_key(id)
    }

    /// Number of packages in the deck cache (PP-71).
    pub fn cached_len(&self) -> usize {
        self.cache.len()
    }

    /// The embedded package identifiers, in identifier order (PP-58).
    pub(crate) fn embedded(&self) -> Vec<PackageId> {
        self.embedded.ids()
    }

    /// One fetch deadline timer (PP-68).
    pub(crate) fn timer(&self, duration: Duration) -> DeckTask {
        (self.timer)(duration)
    }

    /// Stores one fetched package of canonical length `len` that passed
    /// PKR-12 and PP-70; `false` when the PP-71 bounds refuse it (PP-72).
    pub(crate) fn install(&mut self, package: Package, len: usize) -> bool {
        let id = package.id();
        if self.cache.contains_key(&id) || self.embedded.package(&id).is_some() {
            return true;
        }
        let bytes = self.cache_bytes.saturating_add(len);
        if self.cache.len() >= DECK_MAX_CACHED_PACKAGES || bytes > DECK_MAX_CACHE_BYTES {
            return false;
        }
        self.cache.insert(id, package);
        self.cache_bytes = bytes;
        true
    }

    /// The task compiling the viewer module of `id` off the owner (PP-76),
    /// or `None` when the deck holds no bytes of it.
    pub(crate) fn compile_task(
        &self,
        id: &PackageId,
    ) -> Option<(oneshot::Receiver<Option<SendViewerFactory>>, DeckTask)> {
        let package = self.package(id)?;
        let module = package.viewer().to_vec();
        let manifest = package.manifest().clone();
        let built_in_trusted = self.embedded.package(id).is_some();
        let compile = Arc::clone(&self.compile);
        let (reply, compiled) = oneshot::channel();
        let task: DeckTask = Box::pin(async move {
            // A dropped receiver means the session ended.
            drop(reply.send(compile(&module, &manifest, built_in_trusted)));
        });
        Some((compiled, task))
    }

    /// Records the outcome of one compile for a record of `app`.
    pub(crate) fn compiled(
        &mut self,
        id: PackageId,
        app: &str,
        factory: Option<SendViewerFactory>,
    ) {
        let schema = self.schemas.get(app).copied();
        let (Some(factory), Some(schema)) = (factory, schema) else {
            self.broken.insert(id);
            return;
        };
        let viewer = DeckViewer {
            factory,
            schema_version: schema.schema_version,
            registry: schema.registry,
        };
        let app = app.to_owned();
        self.compiled.insert(id, Compiled { app, viewer });
    }

    /// Resolves the viewer of `package` for a record of application `app`.
    pub(crate) fn lookup(&self, app: &str, package: &PackageId) -> Lookup {
        if let Some(compiled) = self.compiled.get(package) {
            return if compiled.app == app {
                Lookup::Ready(compiled.viewer.clone())
            } else {
                Lookup::Unavailable
            };
        }
        if !self.schemas.contains_key(app) {
            return Lookup::Unavailable;
        }
        let Some(bytes) = self.package(package) else {
            return Lookup::Missing;
        };
        if bytes.manifest().id() != app || self.broken.contains(package) {
            return Lookup::Unavailable;
        }
        Lookup::Compile
    }

    fn package(&self, id: &PackageId) -> Option<&Package> {
        self.embedded.package(id).or_else(|| self.cache.get(id))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use lattice_app_package::{InstanceMode, MAX_PACKAGE_BYTES, Manifest, Package, Runner};
    use lattice_demo_package::{APP_ID, PACKAGE_BYTES, SCHEMA_VERSION, demo_registry};

    use super::{
        AppSchema, CompileViewer, DECK_MAX_CACHE_BYTES, DECK_MAX_CACHED_PACKAGES, Lookup,
        ViewerPackages,
    };
    use crate::serve::DeckPackages;

    const OTHER_APP: &str = "dev.lattice.other";

    fn schema() -> AppSchema {
        AppSchema {
            schema_version: SCHEMA_VERSION,
            registry: demo_registry,
        }
    }

    fn never_compiles() -> CompileViewer {
        Arc::new(|_, _, _| None)
    }

    fn viewers(embedded: &[Package]) -> ViewerPackages {
        let mut viewers = ViewerPackages::new(
            never_compiles(),
            Box::new(|_| Box::pin(std::future::pending())),
            DeckPackages::new(embedded),
        );
        viewers.register_schema(APP_ID, schema());
        viewers.register_schema(OTHER_APP, schema());
        viewers
    }

    fn demo() -> Package {
        Package::decode(PACKAGE_BYTES).expect("committed demo package")
    }

    /// A distinct fixture package whose viewer module holds `len` bytes.
    fn fixture(n: usize, len: usize) -> Package {
        let manifest = Manifest::try_new(
            APP_ID.to_owned(),
            &format!("0.{n}.0"),
            "lattice:app@1.0.0",
            InstanceMode::Pane,
            Runner::None,
            Vec::new(),
        )
        .expect("valid manifest");
        Package::try_new(manifest, None, vec![0; len]).expect("valid package")
    }

    fn outcome(lookup: &Lookup) -> &'static str {
        match lookup {
            Lookup::Ready(_) => "ready",
            Lookup::Missing => "missing",
            Lookup::Compile => "compile",
            Lookup::Unavailable => "unavailable",
        }
    }

    #[test]
    fn lookup_follows_the_viewer_resolution_table() {
        let id = demo().id();
        let empty = viewers(&[]);
        assert_eq!(outcome(&empty.lookup(APP_ID, &id)), "missing", "case=pp-49");
        let mut sources = viewers(&[demo()]);
        let cases = [
            ("pp-59-app-mismatch", OTHER_APP, "unavailable"),
            ("pp-60-unknown-schema", "dev.lattice.unknown", "unavailable"),
            ("pp-76-compile-first", APP_ID, "compile"),
        ];
        for (name, app, want) in cases {
            assert_eq!(outcome(&sources.lookup(app, &id)), want, "case={name}");
        }
        sources.compiled(id, APP_ID, None);
        assert_eq!(
            outcome(&sources.lookup(APP_ID, &id)),
            "unavailable",
            "case=pp-61-broken"
        );
    }

    #[test]
    fn only_embedded_packages_are_offered_pp_58_pp_63() {
        let mut sources = viewers(&[]);
        let fetched = demo();
        let id = fetched.id();
        assert!(
            sources.install(fetched, PACKAGE_BYTES.len()),
            "case=installed"
        );
        assert!(sources.is_cached(&id), "case=cached");
        assert!(sources.embedded().is_empty(), "case=not-offered");
        assert_eq!(
            outcome(&sources.lookup(APP_ID, &id)),
            "compile",
            "case=pp-65"
        );
        let embedding = viewers(&[demo()]);
        assert!(!embedding.is_cached(&id), "case=embedded-not-cached");
        assert_eq!(embedding.embedded(), [id], "case=offered");
    }

    #[test]
    fn many_distinct_packages_stop_at_the_count_bound_pp_71_pp_72() {
        let mut sources = viewers(&[]);
        for n in 0..DECK_MAX_CACHED_PACKAGES {
            assert!(sources.install(fixture(n, 8), 64), "case=install-{n}");
        }
        let refused = fixture(DECK_MAX_CACHED_PACKAGES, 8);
        let id = refused.id();
        assert!(!sources.install(refused, 64), "case=count-refused");
        assert!(!sources.is_cached(&id), "case=uncached");
        assert_eq!(sources.cached_len(), DECK_MAX_CACHED_PACKAGES, "case=len");
    }

    #[test]
    fn large_packages_stop_at_the_byte_bound_pp_71_pp_72() {
        let mut sources = viewers(&[]);
        let fit = DECK_MAX_CACHE_BYTES / MAX_PACKAGE_BYTES;
        for n in 0..fit {
            assert!(
                sources.install(fixture(n, 8), MAX_PACKAGE_BYTES),
                "case=install-{n}"
            );
        }
        assert!(
            !sources.install(fixture(fit, 8), MAX_PACKAGE_BYTES),
            "case=bytes-refused"
        );
        assert_eq!(sources.cached_len(), fit, "case=len");
    }
    fn capability_fixture(version: &str) -> Package {
        let manifest = Manifest::try_new_with_capabilities(
            OTHER_APP.to_owned(),
            version,
            "lattice:app@1.1.0",
            InstanceMode::Pane,
            Runner::None,
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
        )
        .expect("valid 1.1 manifest");
        Package::try_new(manifest, None, b"viewer".to_vec()).expect("valid package")
    }

    fn trust_sources(embedded: &[Package]) -> (ViewerPackages, std::sync::mpsc::Receiver<bool>) {
        let (tx, rx) = std::sync::mpsc::sync_channel(4);
        let compile: CompileViewer = Arc::new(move |_, _, built_in_trusted| {
            tx.try_send(built_in_trusted).expect("trust reports");
            None
        });
        let mut sources = ViewerPackages::new(
            compile,
            Box::new(|_| Box::pin(std::future::pending())),
            DeckPackages::new(embedded),
        );
        sources.register_schema(OTHER_APP, schema());
        (sources, rx)
    }

    #[test]
    fn compile_trust_is_true_only_for_embedded_builtins() {
        use std::task::{Context, Poll, Waker};

        let embedded = capability_fixture("0.1.0");
        let (sources, trust) = trust_sources(std::slice::from_ref(&embedded));
        let (reply, mut task) = sources
            .compile_task(&embedded.id())
            .expect("embedded compile task");
        let mut cx = Context::from_waker(Waker::noop());
        assert!(matches!(task.as_mut().poll(&mut cx), Poll::Ready(())));
        assert!(
            trust.recv().expect("embedded trust"),
            "case=embedded-trusted"
        );
        drop(reply);

        let fetched = capability_fixture("0.2.0");
        let id = fetched.id();
        let (mut sources, trust) = trust_sources(&[]);
        assert!(sources.install(fetched, 64), "case=installed");
        let (reply, mut task) = sources.compile_task(&id).expect("fetched compile task");
        assert!(matches!(task.as_mut().poll(&mut cx), Poll::Ready(())));
        assert!(
            !trust.recv().expect("fetched trust"),
            "case=fetched-untrusted"
        );
        drop(reply);
    }
}
