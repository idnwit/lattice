//! Owner-side settling of instance calls: routing failures, cancelled
//! callers, and repeated closes never strand an instance in `closing`.

use std::collections::BTreeSet;
use std::num::NonZeroU64;
use std::sync::Arc;

use lattice_app_host::{AppHost, DesiredPackage, ProjectId};
use lattice_app_package::{InstanceMode, Manifest, PackageId, Runner};
use lattice_demo_package::{APP_ID, RUNNER_COMPONENT, SCHEMA_VERSION, demo_registry};
use lattice_wasm_engine::{EngineLimits, WasmEngine};
use lattice_workspace::{INSTANCES_STREAM, InstanceCloseRequest, instance_state_stream_name};
use tokio::sync::oneshot;

use super::{Entropy, InstanceCall, InstanceRequest, settle};

const FIXTURE_PROJECT: &str = "f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1";

fn host_with_pane_instance() -> (AppHost, String) {
    let engine = WasmEngine::new(EngineLimits::default()).expect("engine");
    let runner = Arc::new(engine.compile_runner(RUNNER_COMPONENT).expect("runner"));
    let manifest = Manifest::try_new(
        APP_ID.to_owned(),
        "1.0.0",
        "lattice:app@1.0.0",
        InstanceMode::Pane,
        Runner::Wasm,
        Vec::new(),
    )
    .expect("manifest");
    let id = PackageId::of_bytes(b"demo@1");
    let package = DesiredPackage::new(id, manifest, SCHEMA_VERSION, demo_registry, runner);
    let fixture = ProjectId::new(FIXTURE_PROJECT).expect("fixture");
    let mut host = AppHost::new().expect("host");
    host.reconcile(&[package], BTreeSet::from([fixture]), &mut || {
        NonZeroU64::MIN
    });
    let iid = host
        .create_pane_instance(APP_ID, FIXTURE_PROJECT, [3; 16], NonZeroU64::MIN)
        .expect("created");
    (host, iid.as_str().to_owned())
}

fn close(iid: &str) -> (InstanceRequest, oneshot::Receiver<Option<bytes::Bytes>>) {
    let (reply, answer) = oneshot::channel();
    let call = InstanceCall::Close(InstanceCloseRequest {
        iid: iid.to_owned(),
    });
    (InstanceRequest { call, reply }, answer)
}

fn no_entropy() -> Entropy {
    Box::new(|_out: &mut [u8]| false)
}

fn assert_removed(host: &AppHost, iid: &str, case: &str) {
    assert_eq!(host.instance_status(iid), None, "case={case}");
    let stream = lattice_workspace::InstanceId::new(iid).map(|id| instance_state_stream_name(&id));
    let state = stream.and_then(|name| host.owner().state(&name).cloned());
    assert_eq!(state, None, "case={case} stream retired");
    let records = host.owner().state(INSTANCES_STREAM).cloned();
    let present =
        matches!(records, Some(lattice_sync_state::Node::Map(map)) if map.contains_key(iid));
    assert!(!present, "case={case} record removed");
}

#[test]
fn a_routing_error_still_answers_and_finishes_the_close() {
    let (mut host, iid) = host_with_pane_instance();
    let (request, mut answer) = close(&iid);
    let got = settle(&mut host, &mut no_entropy(), request, |_| Err("route"));
    assert_eq!(got, Err("route"));
    let ok = lattice_workspace::encode_canonical(&lattice_workspace::InstanceCloseResponse::Ok);
    assert_eq!(
        answer.try_recv().ok().flatten().as_deref(),
        Some(ok.as_slice())
    );
    assert_removed(&host, &iid, "route-error");
}

#[test]
fn a_cancelled_caller_still_gets_its_instance_closed() {
    let (mut host, iid) = host_with_pane_instance();
    let (request, answer) = close(&iid);
    drop(answer);
    let got = settle(&mut host, &mut no_entropy(), request, |_| Ok::<(), ()>(()));
    assert_eq!(got, Ok(()));
    assert_removed(&host, &iid, "cancelled");
}

#[test]
fn ir18_a_repeat_close_of_a_closing_instance_is_ok_and_finishes() {
    let (mut host, iid) = host_with_pane_instance();
    host.begin_pane_close(&iid)
        .expect("first close commits closing");
    let (request, mut answer) = close(&iid);
    let got = settle(&mut host, &mut no_entropy(), request, |_| Ok::<(), ()>(()));
    assert_eq!(got, Ok(()));
    assert_eq!(
        answer.try_recv().ok().flatten().as_deref(),
        Some([0_u8].as_slice())
    );
    assert_removed(&host, &iid, "repeat");
}
