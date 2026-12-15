//! Fail-closed 1.1.0 component inspection: granted capability imports only
//! and every 1.1.0 required export signature (WA-2, WA-21, WA-22, WR-6).

use wasmtime::Engine;
use wasmtime::component::Component;
use wasmtime::component::types::{ComponentFunc, ComponentInstance, ComponentItem};

use lattice_wasm_runtime::World;

use crate::error::WasmEngineError;
use crate::host::{RunnerGrants, ViewerGrants};
use crate::inspect::bounded_import_name;
use crate::inspect::wrong_world;
use crate::inspect_types::{import_signature_valid, is_type_only_instance, signature_valid};

/// Which 1.1.0 capability interfaces this instantiation may import.
#[derive(Clone, Copy, Debug)]
pub(crate) struct AllowedImports {
    pub(crate) world: World,
    pub(crate) process: bool,
    pub(crate) settings: bool,
    pub(crate) effects: bool,
    pub(crate) query: bool,
}

impl AllowedImports {
    pub(crate) const fn runner(grants: RunnerGrants) -> Self {
        Self {
            world: World::Runner,
            process: grants.allows_process(),
            settings: false,
            effects: false,
            query: false,
        }
    }

    pub(crate) const fn viewer(grants: ViewerGrants) -> Self {
        Self {
            world: World::Viewer,
            process: false,
            settings: grants.allows_settings(),
            effects: grants.allows_effects(),
            query: grants.allows_query(),
        }
    }

    fn interface_allowed(self, name: &str) -> bool {
        match (self.world, name) {
            (World::Runner, "lattice:app/process-host@1.1.0") => self.process,
            (World::Viewer, "lattice:app/settings-host@1.1.0") => self.settings,
            (World::Viewer, "lattice:app/effects-host@1.1.0") => self.effects,
            (World::Viewer, "lattice:app/query-host@1.1.0") => self.query,
            _ => false,
        }
    }
}

/// Validates one compiled 1.1.0 component before instantiation.
pub(crate) fn validate_component_v1_1(
    engine: &Engine,
    component: &Component,
    allowed: AllowedImports,
) -> Result<(), WasmEngineError> {
    validate_imports_v1_1(engine, component, allowed)?;
    validate_exports_v1_1(engine, component, allowed.world)
}

fn validate_imports_v1_1(
    engine: &Engine,
    component: &Component,
    allowed: AllowedImports,
) -> Result<(), WasmEngineError> {
    for (name, item) in component.component_type().imports(engine) {
        let permitted = match &item.ty {
            ComponentItem::Type(_) => true,
            ComponentItem::ComponentInstance(instance) => {
                validate_import_instance(engine, name, instance, allowed)?
            }
            _ => false,
        };
        if !permitted {
            return Err(forbidden(name));
        }
    }
    Ok(())
}

fn validate_import_instance(
    engine: &Engine,
    name: &str,
    instance: &ComponentInstance,
    allowed: AllowedImports,
) -> Result<bool, WasmEngineError> {
    if is_type_only_instance(engine, instance) {
        return Ok(true);
    }
    if !allowed.interface_allowed(name) {
        return Ok(false);
    }
    let interface = interface_short_name(name).ok_or_else(|| forbidden(name))?;
    validate_interface_shape(engine, name, instance, allowed.world, interface)?;
    Ok(true)
}

fn validate_interface_shape(
    engine: &Engine,
    name: &str,
    instance: &ComponentInstance,
    world: World,
    interface: &str,
) -> Result<(), WasmEngineError> {
    let expected = expected_import_functions(interface);
    for (export_name, item) in instance.exports(engine) {
        let func = match &item.ty {
            ComponentItem::Type(_) => continue,
            ComponentItem::ComponentFunc(func) => func,
            _ => return Err(forbidden(name)),
        };
        if !expected.contains(&export_name) || !import_signature_valid(interface, export_name, func)
        {
            return Err(wrong_world(
                world,
                format!("capability import `{name}` has the wrong signature"),
            ));
        }
    }
    Ok(())
}

fn interface_short_name(name: &str) -> Option<&'static str> {
    match name {
        "lattice:app/process-host@1.1.0" => Some("process-host"),
        "lattice:app/settings-host@1.1.0" => Some("settings-host"),
        "lattice:app/effects-host@1.1.0" => Some("effects-host"),
        "lattice:app/query-host@1.1.0" => Some("query-host"),
        _ => None,
    }
}

fn expected_import_functions(interface: &str) -> &'static [&'static str] {
    match interface {
        "process-host" => &["spawn", "write", "resize", "signal", "finish"],
        "settings-host" => &["settings-snapshot"],
        "effects-host" => &["effect"],
        "query-host" => &["query"],
        _ => &[],
    }
}

fn forbidden(name: &str) -> WasmEngineError {
    WasmEngineError::ForbiddenImport {
        name: bounded_import_name(name),
    }
}

fn validate_exports_v1_1(
    engine: &Engine,
    component: &Component,
    world: World,
) -> Result<(), WasmEngineError> {
    let ty = component.component_type();
    for required in world.required_exports_for(lattice_wasm_runtime::V1_1_WIT_VERSION) {
        let item = ty.exports(engine).find(|(name, _)| *name == *required);
        let Some((_, item)) = item else {
            return Err(wrong_world(
                world,
                format!("required export `{required}` is missing"),
            ));
        };
        let ComponentItem::ComponentFunc(func) = &item.ty else {
            return Err(wrong_world(
                world,
                format!("required export `{required}` is not a function"),
            ));
        };
        validate_required_signature(world, required, func)?;
    }
    Ok(())
}

fn validate_required_signature(
    world: World,
    export: &'static str,
    func: &ComponentFunc,
) -> Result<(), WasmEngineError> {
    if signature_valid(world, export, func) {
        Ok(())
    } else {
        Err(wrong_world(
            world,
            format!("required export `{export}` has the wrong signature"),
        ))
    }
}
