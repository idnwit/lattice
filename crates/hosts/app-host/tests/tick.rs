//! Integration tests for 1.4.0 periodic `tick` scheduling and commit.

use std::collections::BTreeSet;
use std::num::NonZeroU64;
use std::sync::Arc;
use std::sync::mpsc::{SyncSender, sync_channel};

use lattice_app_host::{
    AppHost, DesiredPackage, InstancePhase, RunnerDriver, RunnerFactory, scoped_iid,
};
use lattice_app_package::{CapabilityDecl, InstanceMode, Manifest, PackageId, Runner};
use lattice_sync_state::{Node, Registry, encode_node};
use lattice_wasm_engine::WasmEngineError;
use lattice_wasm_runtime::{IntentResult, TimerPolicy};
use lattice_workspace::instance_state_stream_name;

struct TickingRunner {
    ticks: SyncSender<u64>,
    state: u64,
}

impl RunnerDriver for TickingRunner {
    fn init(&mut self, _params: &[u8]) -> Result<(), WasmEngineError> {
        self.state = 0;
        Ok(())
    }

    fn load(&mut self, _state: &[u8]) -> Result<(), WasmEngineError> {
        Ok(())
    }

    fn intent(&mut self, _method: &str, _payload: &[u8]) -> Result<(), WasmEngineError> {
        Ok(())
    }

    fn tick(&mut self) -> Result<(), WasmEngineError> {
        self.state += 1;
        self.ticks
            .try_send(self.state)
            .map_err(|_| WasmEngineError::Engine)?;
        Ok(())
    }

    fn state(&mut self) -> Result<Vec<u8>, WasmEngineError> {
        let node = Node::number(self.state as f64).map_err(|_| WasmEngineError::InvalidEncoding)?;
        Ok(encode_node(&node))
    }

    fn start_transaction_succeeded(&mut self) -> Result<(), WasmEngineError> {
        Ok(())
    }

    fn start_transaction_failed(&mut self) -> Result<(), WasmEngineError> {
        Ok(())
    }

    fn finish_intent_transaction(&mut self) -> Result<(), WasmEngineError> {
        Ok(())
    }

    fn finish_tick_transaction(&mut self) -> Result<(), WasmEngineError> {
        Ok(())
    }

    fn abort_tick_transaction(&mut self) -> Result<(), WasmEngineError> {
        Ok(())
    }

    fn is_dead(&self) -> bool {
        false
    }
}

struct TickingFactory(SyncSender<u64>);

impl RunnerFactory for TickingFactory {
    fn instantiate_runner(&self) -> Result<Box<dyn RunnerDriver>, WasmEngineError> {
        Ok(Box::new(TickingRunner {
            ticks: self.0.clone(),
            state: 0,
        }))
    }
}

fn manifest_with_tick(id: &str, tick_interval_ms: Option<u64>) -> Result<Manifest, String> {
    let caps = if tick_interval_ms.is_some() {
        vec![CapabilityDecl::timer(TimerPolicy::default()).map_err(|e| e.to_string())?]
    } else {
        Vec::new()
    };
    Manifest::try_new_v1_4(
        id.to_owned(),
        "0.1.0",
        "lattice:app@1.4.0",
        InstanceMode::Worker,
        Runner::Wasm,
        Vec::new(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
        caps,
        tick_interval_ms,
    )
    .map_err(|e| e.to_string())
}

#[test]
fn tick_commits_state_delta_without_deck_intent() -> Result<(), Box<dyn std::error::Error>> {
    let (tx, rx) = sync_channel(16);
    let manifest = manifest_with_tick("dev.lattice.stats", Some(100))?;
    let desired = DesiredPackage::new(
        PackageId::of_bytes(&[1_u8; 32]),
        manifest,
        1,
        Registry::new,
        Arc::new(TickingFactory(tx)),
    );
    let mut host = AppHost::new()?;
    let mut inc = 0_u64;
    let outcomes = host.reconcile(&[desired], BTreeSet::new(), &mut || {
        inc += 1;
        NonZeroU64::new(inc).unwrap_or(NonZeroU64::MIN)
    });
    assert!(outcomes.iter().all(|(_, r)| r.is_ok()));

    let iid = scoped_iid(InstanceMode::Worker, "dev.lattice.stats", None);
    let phase = host.instance_status(iid.as_str()).map(|s| s.phase);
    assert_eq!(phase, Some(InstancePhase::Running));
    assert_eq!(host.tick_due_instances(), vec![(iid.to_string(), 100)]);

    let stream = instance_state_stream_name(&iid);
    let tip_before = host.owner().tip(&stream).unwrap_or(0);
    assert_eq!(host.tick_instance(iid.as_str()), Some(IntentResult::Ok));
    assert_eq!(rx.try_iter().collect::<Vec<_>>(), vec![1]);
    let tip_after = host.owner().tip(&stream).unwrap_or(0);
    assert!(tip_after > tip_before, "tick must commit state delta");
    Ok(())
}

#[test]
fn package_without_tick_interval_is_not_scheduled() -> Result<(), Box<dyn std::error::Error>> {
    let (tx, _rx) = sync_channel(16);
    let manifest = manifest_with_tick("dev.lattice.notick", None)?;
    let desired = DesiredPackage::new(
        PackageId::of_bytes(&[2_u8; 32]),
        manifest,
        1,
        Registry::new,
        Arc::new(TickingFactory(tx)),
    );
    let mut host = AppHost::new()?;
    let mut inc = 0_u64;
    let _ = host.reconcile(&[desired], BTreeSet::new(), &mut || {
        inc += 1;
        NonZeroU64::new(inc).unwrap_or(NonZeroU64::MIN)
    });
    assert!(host.tick_due_instances().is_empty());
    Ok(())
}
