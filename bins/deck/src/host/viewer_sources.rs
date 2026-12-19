//! Deck-wide viewer sources and embedded packages (PP-22, PP-46, PP-58).

use std::error::Error;
use std::rc::Rc;
use std::sync::Arc;

use lattice_app_package::{Manifest, Package, SettingsSnapshot};
use lattice_deck_bridge::{EffectDispatcher, HostedViewerFactory};
use lattice_deck_session::{
    AppSchema, CompileViewer, DeckPackages, FetchTimer, SendViewerFactory, ViewerPackages,
};
use lattice_demo_package::{APP_ID, PACKAGE_BYTES, SCHEMA_VERSION, demo_registry};
use lattice_files_package::{
    APP_ID as FILES_APP_ID, PACKAGE_BYTES as FILES_PACKAGE_BYTES,
    SCHEMA_VERSION as FILES_SCHEMA_VERSION, files_registry,
};
use lattice_reliable_contract::ReliableConn;
use lattice_rpc::MethodRouter;
use lattice_stats_package::{
    APP_ID as STATS_APP_ID, PACKAGE_BYTES as STATS_PACKAGE_BYTES,
    SCHEMA_VERSION as STATS_SCHEMA_VERSION, stats_registry,
};
use lattice_terminal_package::{
    APP_ID as TERMINAL_APP_ID, PACKAGE_BYTES as TERMINAL_PACKAGE_BYTES,
    SCHEMA_VERSION as TERMINAL_SCHEMA_VERSION, terminal_registry,
};
use lattice_wasm_engine::{AsyncWasmEngine, EngineLimits, ViewerGrants, WasmEngine};

/// Viewer sources and router of the deck's embedded packages.
pub(super) type ViewerSources<C> = (ViewerPackages, Rc<MethodRouter<<C as ReliableConn>::Send>>);

fn viewer_grants(manifest: &Manifest, built_in_trusted: bool) -> ViewerGrants {
    let api = manifest.api_version();
    ViewerGrants::from_manifest(
        api.major,
        api.minor,
        manifest.settings().len(),
        manifest.queries().len(),
        built_in_trusted,
    )
}

/// Compiles one package viewer module on the 1.0.0 through 1.3.0 path.
///
/// 1.1.0 through 1.3.0 viewers receive only the capability grants their
/// built-in trust and manifest declarations allow (WR-68, EF-27, WA-46) and
/// a cached canonical settings snapshot.
fn compile_module(
    engine: &WasmEngine,
    async_engine: &AsyncWasmEngine,
    module: &[u8],
    manifest: &Manifest,
    built_in_trusted: bool,
    effects: &Arc<dyn EffectDispatcher>,
) -> Option<SendViewerFactory> {
    if manifest.uses_v1_4_layout() {
        let snapshot = SettingsSnapshot::from_defaults(manifest.settings())
            .ok()?
            .encode();
        let grants = viewer_grants(manifest, built_in_trusted);
        let viewer = async_engine.compile_viewer_v1_4(module, grants).ok()?;
        let factory = HostedViewerFactory::new_v1_4(viewer, snapshot, Arc::clone(effects)).ok()?;
        return Some(Arc::new(factory) as SendViewerFactory);
    }
    if manifest.uses_v1_3_layout() {
        let snapshot = SettingsSnapshot::from_defaults(manifest.settings())
            .ok()?
            .encode();
        let grants = viewer_grants(manifest, built_in_trusted);
        let viewer = async_engine.compile_viewer_v1_3(module, grants).ok()?;
        let factory = HostedViewerFactory::new_v1_3(viewer, snapshot, Arc::clone(effects)).ok()?;
        return Some(Arc::new(factory) as SendViewerFactory);
    }
    if manifest.uses_v1_2_layout() {
        let snapshot = SettingsSnapshot::from_defaults(manifest.settings())
            .ok()?
            .encode();
        let grants = viewer_grants(manifest, built_in_trusted);
        let viewer = engine.compile_viewer_v1_2(module, grants).ok()?;
        let factory = HostedViewerFactory::new_v1_2(viewer, snapshot, Arc::clone(effects)).ok()?;
        return Some(Arc::new(factory) as SendViewerFactory);
    }
    if manifest.uses_v1_1_layout() {
        let snapshot = SettingsSnapshot::from_defaults(manifest.settings())
            .ok()?
            .encode();
        let grants = viewer_grants(manifest, built_in_trusted);
        let viewer = engine.compile_viewer_v1_1(module, grants).ok()?;
        let factory = HostedViewerFactory::new(viewer, snapshot, Arc::clone(effects)).ok()?;
        return Some(Arc::new(factory) as SendViewerFactory);
    }
    let viewer = engine.compile_viewer(module).ok()?;
    Some(Arc::new(viewer) as SendViewerFactory)
}

/// Builds the deck-wide viewer sources and its embedded packages.
///
/// The shipping deck embeds the demo and terminal packages. The local
/// Docker test setup build (`test-apps`) also embeds and registers the
/// sample package. Manifest versions select the 1.0.0 through 1.3.0 viewer
/// compile path, with 1.1.0+ grants derived from the manifest (WR-68) and the
/// cached canonical `SettingsSnapshot` defaults (ST-35, ST-37).
pub(super) fn build<C>(
    timer: FetchTimer,
    effects: Arc<dyn EffectDispatcher>,
) -> Result<ViewerSources<C>, Box<dyn Error>>
where
    C: ReliableConn + Clone + Sync + 'static,
    C::Send: 'static,
{
    let engine = WasmEngine::new(EngineLimits::default())?;
    let async_engine = AsyncWasmEngine::new(EngineLimits::default())?;
    let compile: CompileViewer = Arc::new(move |module, manifest, built_in_trusted| {
        compile_module(
            &engine,
            &async_engine,
            module,
            manifest,
            built_in_trusted,
            &effects,
        )
    });
    let demo = Package::decode(PACKAGE_BYTES)?;
    let terminal = Package::decode(TERMINAL_PACKAGE_BYTES)?;
    let files = Package::decode(FILES_PACKAGE_BYTES)?;
    let stats = Package::decode(STATS_PACKAGE_BYTES)?;
    let mut embedded_packages = vec![&demo, &terminal, &files, &stats];
    #[cfg(feature = "test-apps")]
    let sample = Package::decode(lattice_sample_package::PACKAGE_BYTES)?;
    #[cfg(feature = "test-apps")]
    embedded_packages.push(&sample);
    let embedded = DeckPackages::new(embedded_packages);
    let mut methods = MethodRouter::new();
    embedded.register(&mut methods);
    let mut viewers = ViewerPackages::new(compile, timer, embedded);
    register_schemas(&mut viewers);
    Ok((viewers, Rc::new(methods)))
}

fn register_schemas(viewers: &mut ViewerPackages) {
    viewers.register_schema(
        APP_ID,
        AppSchema {
            schema_version: SCHEMA_VERSION,
            registry: demo_registry,
        },
    );
    viewers.register_schema(
        TERMINAL_APP_ID,
        AppSchema {
            schema_version: TERMINAL_SCHEMA_VERSION,
            registry: terminal_registry,
        },
    );
    viewers.register_schema(
        FILES_APP_ID,
        AppSchema {
            schema_version: FILES_SCHEMA_VERSION,
            registry: files_registry,
        },
    );
    viewers.register_schema(
        STATS_APP_ID,
        AppSchema {
            schema_version: STATS_SCHEMA_VERSION,
            registry: stats_registry,
        },
    );
    #[cfg(feature = "test-apps")]
    viewers.register_schema(
        lattice_sample_package::APP_ID,
        AppSchema {
            schema_version: lattice_sample_package::SCHEMA_VERSION,
            registry: lattice_sync_state::Registry::new,
        },
    );
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use lattice_app_package::{
        InstanceMode, Manifest, Runner, SettingDecl, SettingScope, SettingType, SettingValue,
    };
    use lattice_deck_bridge::{EffectDispatcher, UnavailableEffects};
    use lattice_wasm_engine::{AsyncWasmEngine, EngineLimits, WasmEngine};
    use lattice_wasm_runtime::RenderEnv;

    use super::compile_module;

    const V1_2_VIEWER: &[u8] = include_bytes!(
        "../../../../crates/hosts/wasm-engine/fixtures/bin/v1-2-viewer.component.wasm"
    );
    const V1_3_VIEWER: &[u8] = include_bytes!(
        "../../../../crates/hosts/wasm-engine/fixtures/bin/v1-3-viewer.component.wasm"
    );

    fn sample_setting() -> SettingDecl {
        SettingDecl::try_new(
            "font_size".to_owned(),
            SettingType::Int,
            SettingValue::Int(13),
            SettingScope::User,
            "Font size".to_owned(),
            "Terminal font size".to_owned(),
            Some(8),
            Some(32),
            Vec::new(),
            None,
            false,
        )
        .expect("valid setting")
    }

    fn manifest_with(api: &str, settings: Vec<SettingDecl>, queries: Vec<String>) -> Manifest {
        Manifest::try_new_with_capabilities(
            "dev.lattice.viewer".to_owned(),
            "0.1.0",
            api,
            InstanceMode::Pane,
            Runner::Wasm,
            Vec::new(),
            Vec::new(),
            settings,
            queries,
        )
        .expect("valid test manifest")
    }

    #[test]
    fn api_1_3_viewer_routes_through_async_world_package_version() {
        let engine = WasmEngine::new(EngineLimits::default()).expect("engine");
        let async_engine = AsyncWasmEngine::new(EngineLimits::default()).expect("async engine");
        let manifest = manifest_with(
            "lattice:app@1.3.0",
            vec![sample_setting()],
            vec!["search".to_owned()],
        );
        let effects: Arc<dyn EffectDispatcher> = Arc::new(UnavailableEffects);
        let factory = compile_module(
            &engine,
            &async_engine,
            V1_3_VIEWER,
            &manifest,
            true,
            &effects,
        )
        .expect("1.3 viewer routes through the 1.3 compile path");
        let mut viewer = factory.instantiate_viewer().expect("instantiates");
        viewer.load(b"state").expect("load");
        viewer.settings_changed().expect("settings host call");
        let env = RenderEnv {
            instance: "0123456789abcdef0123456789abcdef".to_owned(),
            project: None,
            focused_instance: None,
            focused_project: None,
        };
        assert_eq!(
            viewer.render(&env).expect("render"),
            b"tree:0123456789abcdef0123456789abcdef"
        );
    }

    #[test]
    fn compile_module_rejects_undeclared_or_untrusted_viewer_grants() {
        let engine = WasmEngine::new(EngineLimits::default()).expect("engine");
        let async_engine = AsyncWasmEngine::new(EngineLimits::default()).expect("async engine");
        let effects: Arc<dyn EffectDispatcher> = Arc::new(UnavailableEffects);
        let cases = [
            (
                "v1.3-no-settings",
                V1_3_VIEWER,
                manifest_with("lattice:app@1.3.0", Vec::new(), vec!["search".to_owned()]),
                true,
            ),
            (
                "v1.3-no-queries",
                V1_3_VIEWER,
                manifest_with("lattice:app@1.3.0", vec![sample_setting()], Vec::new()),
                true,
            ),
            (
                "v1.3-untrusted",
                V1_3_VIEWER,
                manifest_with(
                    "lattice:app@1.3.0",
                    vec![sample_setting()],
                    vec!["search".to_owned()],
                ),
                false,
            ),
            (
                "v1.2-no-settings",
                V1_2_VIEWER,
                manifest_with("lattice:app@1.2.0", Vec::new(), Vec::new()),
                true,
            ),
        ];
        for (name, module, manifest, trusted) in cases {
            assert!(
                compile_module(&engine, &async_engine, module, &manifest, trusted, &effects)
                    .is_none(),
                "case={name}"
            );
        }
    }

    #[test]
    fn api_1_2_viewer_with_host_imports_compiles_and_instantiates() {
        let engine = WasmEngine::new(EngineLimits::default()).expect("engine");
        let async_engine = AsyncWasmEngine::new(EngineLimits::default()).expect("async engine");
        let manifest = manifest_with("lattice:app@1.2.0", vec![sample_setting()], Vec::new());
        let effects: Arc<dyn EffectDispatcher> = Arc::new(UnavailableEffects);
        let factory = compile_module(
            &engine,
            &async_engine,
            V1_2_VIEWER,
            &manifest,
            true,
            &effects,
        )
        .expect("1.2 viewer routes through the 1.2 compile path");
        let mut viewer = factory.instantiate_viewer().expect("instantiates");
        viewer.load(b"state").expect("load");
        viewer.settings_changed().expect("settings host call");
        let env = RenderEnv {
            instance: "0123456789abcdef0123456789abcdef".to_owned(),
            project: None,
            focused_instance: None,
            focused_project: None,
        };
        assert_eq!(
            viewer.render(&env).expect("render"),
            b"tree:0123456789abcdef0123456789abcdef"
        );
    }
}
