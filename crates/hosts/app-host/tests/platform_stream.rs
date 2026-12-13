//! Platform streams beside `/instances`: the host's sync owner serves a
//! worker stream such as `/workspace` (WSPC-1) on the same channels, while
//! the `/instances` family stays host-written.

use std::collections::BTreeMap;

use lattice_app_host::{AppHost, AppHostError};
use lattice_sync_owner::{OwnerError, StreamSpec};
use lattice_sync_state::{Batch, DeltaOp, Node, Op, Path, Registry};

fn spec(name: &str) -> StreamSpec {
    StreamSpec::memory(name, 9, 1, Node::Map(BTreeMap::new()), Registry::new())
}

fn set_key() -> Batch {
    Batch::new(vec![DeltaOp::new(
        Path::root(),
        Op::map_set("k", Node::string("v")),
    )])
}

#[test]
fn a_platform_stream_registers_and_commits_beside_instances() {
    let mut host = AppHost::new().expect("host");
    host.register_platform_stream(spec("/workspace"))
        .expect("register");
    host.commit_platform_stream("/workspace", &set_key())
        .expect("commit");
    assert_eq!(host.owner().tip("/workspace"), Some(1));
    assert_eq!(host.owner().tip("/instances"), Some(0));
}

#[test]
fn the_instances_family_is_reserved_for_the_host() {
    let mut host = AppHost::new().expect("host");
    for name in [
        "/instances",
        "/instances/0123456789abcdef0123456789abcdef/state",
    ] {
        assert_eq!(
            host.register_platform_stream(spec(name)),
            Err(AppHostError::ReservedStream {
                name: name.to_owned()
            }),
            "case={name}"
        );
        assert_eq!(
            host.commit_platform_stream(name, &set_key()),
            Err(AppHostError::ReservedStream {
                name: name.to_owned()
            }),
            "case={name}"
        );
    }
    assert_eq!(
        host.commit_platform_stream("/absent", &set_key()),
        Err(AppHostError::Owner(OwnerError::UnknownStream))
    );
}
