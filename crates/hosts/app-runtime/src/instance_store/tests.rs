//! Bounds and roundtrip tests of the instance creation-fact store.

use lattice_app_host::{CreationFact, ProjectId};
use lattice_app_package::InstanceMode;
use lattice_workspace::{IDIR_MAX_INSTANCES, InstanceId};

use super::{IDIR_STORE_FILE, IDIR_STORE_MAX_BYTES, InstanceStore};

const PACKAGE: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const PROJECT: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

fn fact(index: u32, params: String) -> CreationFact {
    let iid = InstanceId::new(&format!("{index:032x}")).expect("valid iid");
    CreationFact::try_new(
        iid,
        "dev.lattice.sample".to_owned(),
        PACKAGE.to_owned(),
        InstanceMode::Pane,
        ProjectId::new(PROJECT).expect("valid project"),
        params,
    )
    .expect("valid fact")
}

#[test]
fn a_written_store_loads_back_sorted_by_iid() {
    let dir = tempfile::tempdir().expect("data dir");
    let (store, facts) = InstanceStore::load(dir.path()).expect("absent store");
    assert!(facts.is_empty(), "case=absent");
    let written = vec![fact(2, String::new()), fact(1, "x".to_owned())];
    store.write(&written).expect("write");
    let (_, loaded) = InstanceStore::load(dir.path()).expect("load");
    assert_eq!(loaded.len(), 2, "case=count");
    assert_eq!(
        loaded[0].iid().as_str(),
        format!("{:032x}", 1),
        "case=sorted"
    );
    assert_eq!(loaded[0].params(), "x", "case=params");
    assert_eq!(
        loaded[1].iid().as_str(),
        format!("{:032x}", 2),
        "case=sorted"
    );
    assert!(
        !std::fs::read_dir(dir.path())
            .expect("entries")
            .any(|entry| entry
                .expect("entry")
                .file_name()
                .to_string_lossy()
                .contains(".tmp.")),
        "case=atomic temp removed"
    );
}

#[test]
fn the_store_refuses_more_than_idir_max_instances() {
    let dir = tempfile::tempdir().expect("data dir");
    let (store, _) = InstanceStore::load(dir.path()).expect("absent store");
    let facts: Vec<CreationFact> = (0..=IDIR_MAX_INSTANCES as u32)
        .map(|index| fact(index, String::new()))
        .collect();
    assert!(store.write(&facts).is_err(), "case=too many");
    assert!(
        !dir.path().join(IDIR_STORE_FILE).exists(),
        "case=no file written"
    );
}

#[test]
fn idir_store_max_bytes_holds_max_instances_at_their_bounds() {
    let dir = tempfile::tempdir().expect("data dir");
    let (store, _) = InstanceStore::load(dir.path()).expect("absent store");
    let params = "\u{1}".repeat(1024);
    let facts: Vec<CreationFact> = (0..IDIR_MAX_INSTANCES as u32)
        .map(|index| fact(index, params.clone()))
        .collect();
    store.write(&facts).expect("max bounded store fits");
    let bytes = std::fs::read(dir.path().join(IDIR_STORE_FILE)).expect("store file");
    assert!(
        bytes.len() <= IDIR_STORE_MAX_BYTES,
        "case=size {} > {}",
        bytes.len(),
        IDIR_STORE_MAX_BYTES
    );
    let (_, loaded) = InstanceStore::load(dir.path()).expect("load");
    assert_eq!(loaded.len(), IDIR_MAX_INSTANCES, "case=all loaded");
}
