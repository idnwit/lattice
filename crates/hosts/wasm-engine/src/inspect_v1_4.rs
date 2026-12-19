//! Fail-closed 1.4.0 component inspection: granted capability imports only
//! (including runner-only `timer-host@1.4.0`) and every required export
//! signature (WA-47 through WA-56, WR-97).

use wasmtime::Engine;
use wasmtime::component::Component;
use wasmtime::component::types::{ComponentInstance, ComponentItem};

use lattice_wasm_runtime::{V1_4_WIT_VERSION, World};

use crate::error::WasmEngineError;
use crate::host::ViewerGrants;
use crate::inspect::{bounded_import_name, wrong_world};
use crate::inspect_types::{
    import_signature_valid_v1_4, is_type_only_instance, signature_valid_v1_3,
};

/// Which 1.4.0 capability interfaces this instantiation may import.
#[derive(Clone, Copy, Debug)]
pub(crate) struct AllowedImportsV1_4 {
    pub(crate) world: World,
    pub(crate) process: bool,
    pub(crate) fs: bool,
    pub(crate) net: bool,
    pub(crate) timer: bool,
    pub(crate) settings: bool,
    pub(crate) effects: bool,
    pub(crate) query: bool,
}

impl AllowedImportsV1_4 {
    pub(crate) const fn runner(grants: crate::async_runner::AsyncRunnerGrants) -> Self {
        Self {
            world: World::Runner,
            process: grants.allows_process(),
            fs: grants.allows_fs(),
            net: grants.allows_net(),
            timer: grants.allows_timer(),
            settings: false,
            effects: false,
            query: false,
        }
    }

    pub(crate) const fn viewer(grants: ViewerGrants) -> Self {
        Self {
            world: World::Viewer,
            process: false,
            fs: false,
            net: false,
            timer: false,
            settings: grants.allows_settings(),
            effects: grants.allows_effects(),
            query: grants.allows_query(),
        }
    }

    fn interface_allowed(self, name: &str) -> bool {
        match (self.world, name) {
            (World::Runner, "lattice:app/process-host@1.4.0") => self.process,
            (World::Runner, "lattice:app/fs-async-host@1.4.0") => self.fs,
            (World::Runner, "lattice:app/net-host@1.4.0") => self.net,
            (World::Runner, "lattice:app/timer-host@1.4.0") => self.timer,
            (World::Viewer, "lattice:app/settings-host@1.4.0") => self.settings,
            (World::Viewer, "lattice:app/effects-host@1.4.0") => self.effects,
            (World::Viewer, "lattice:app/query-host@1.4.0") => self.query,
            _ => false,
        }
    }
}

/// Validates one compiled 1.4.0 component before instantiation.
pub(crate) fn validate_component_v1_4(
    engine: &Engine,
    component: &Component,
    allowed: AllowedImportsV1_4,
) -> Result<(), WasmEngineError> {
    validate_imports_v1_4(engine, component, allowed)?;
    validate_exports_v1_4(engine, component, allowed.world)
}

fn validate_imports_v1_4(
    engine: &Engine,
    component: &Component,
    allowed: AllowedImportsV1_4,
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
    allowed: AllowedImportsV1_4,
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
    for (export_name, item) in instance.exports(engine) {
        match &item.ty {
            ComponentItem::Type(_) => {}
            ComponentItem::Resource(_) if is_host_resource(interface, export_name) => {}
            ComponentItem::ComponentFunc(func) => {
                if !import_signature_valid_v1_4(interface, export_name, func) {
                    return Err(wrong_world(
                        world,
                        format!("capability import `{name}` has the wrong signature"),
                    ));
                }
            }
            _ => return Err(forbidden(name)),
        }
    }
    Ok(())
}

fn is_host_resource(interface: &str, name: &str) -> bool {
    matches!(
        (interface, name),
        ("fs-async-host", "file") | ("net-host", "tcp-stream")
    )
}

fn interface_short_name(name: &str) -> Option<&'static str> {
    match name {
        "lattice:app/process-host@1.4.0" => Some("process-host"),
        "lattice:app/fs-async-host@1.4.0" => Some("fs-async-host"),
        "lattice:app/net-host@1.4.0" => Some("net-host"),
        "lattice:app/timer-host@1.4.0" => Some("timer-host"),
        "lattice:app/settings-host@1.4.0" => Some("settings-host"),
        "lattice:app/effects-host@1.4.0" => Some("effects-host"),
        "lattice:app/query-host@1.4.0" => Some("query-host"),
        _ => None,
    }
}

fn forbidden(name: &str) -> WasmEngineError {
    WasmEngineError::ForbiddenImport {
        name: bounded_import_name(name),
    }
}

fn validate_exports_v1_4(
    engine: &Engine,
    component: &Component,
    world: World,
) -> Result<(), WasmEngineError> {
    let ty = component.component_type();
    for required in world.required_exports_for(V1_4_WIT_VERSION) {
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
        if !signature_valid_v1_3(world, required, func) {
            return Err(wrong_world(
                world,
                format!("required export `{required}` has the wrong signature"),
            ));
        }
    }
    Ok(())
}
