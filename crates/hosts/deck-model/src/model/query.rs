//! Confirmed-state presence queries: the read side the deck's action
//! sequencing waits on. Every answer reflects only ingested confirmed
//! snapshots, never RPC answers or optimistic mutation.

use lattice_workspace::InstanceId;

use super::DeckModel;
use crate::types::WorkerId;

impl DeckModel {
    /// Whether the confirmed `/instances` directory of `worker` currently
    /// holds a record of `instance`.
    pub fn has_instance(&self, worker: &WorkerId, instance: &InstanceId) -> bool {
        self.workers
            .get(worker)
            .is_some_and(|worker| worker.directory.contains_key(instance))
    }

    /// Whether the confirmed `/workspace` of `worker` currently holds tab
    /// `tab` in session `session`.
    pub fn has_tab(&self, worker: &WorkerId, session: &str, tab: &str) -> bool {
        self.workers.get(worker).is_some_and(|worker| {
            worker
                .workspace
                .sessions
                .iter()
                .filter(|entry| entry.id == session)
                .flat_map(|entry| &entry.tabs)
                .any(|entry| entry.id == tab)
        })
    }

    /// Whether the confirmed `/workspace` of `worker` currently holds
    /// placement `placement` in tab `tab` of any session, attached to
    /// `instance`.
    pub fn has_placement_for(
        &self,
        worker: &WorkerId,
        tab: &str,
        placement: &str,
        instance: &InstanceId,
    ) -> bool {
        self.workers.get(worker).is_some_and(|worker| {
            worker
                .workspace
                .sessions
                .iter()
                .flat_map(|entry| &entry.tabs)
                .filter(|entry| entry.id == tab)
                .flat_map(|entry| &entry.placements)
                .any(|entry| entry.id == placement && &entry.instance == instance)
        })
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use lattice_sync_state::{Batch, DeltaOp, Node, ObjectNode, Op, Path, Segment, apply_batch};
    use lattice_workspace::{instances_registry_v1, workspace_registry_v1};

    use super::*;
    use crate::types::WorkerConfig;
    use crate::{DeckModel, LinkState};

    const IID: &str = "0123456789abcdef0123456789abcdef";

    fn object(type_name: &str, fields: &[(&str, Node)]) -> Node {
        Node::Object(ObjectNode {
            type_name: type_name.to_owned(),
            fields: fields
                .iter()
                .map(|(name, node)| ((*name).to_owned(), node.clone()))
                .collect(),
        })
    }

    fn worker_id() -> WorkerId {
        WorkerId::new("worker-a").expect("worker id")
    }

    fn model() -> DeckModel {
        let mut model = DeckModel::default();
        model.upsert_worker(WorkerConfig::new(
            worker_id(),
            "build-01",
            LinkState::Offline {
                code: "reliable.unreachable",
            },
        ));
        model
    }

    fn directory() -> Node {
        let record = object(
            "instance",
            &[
                ("app", Node::string("demo")),
                ("package", Node::string("pkg")),
                ("mode", Node::string("worker")),
                ("phase", Node::string("running")),
                ("params", Node::string("")),
                ("extension_points", Node::List(vec![])),
            ],
        );
        Node::Map(BTreeMap::from([(IID.to_owned(), record)]))
    }

    fn workspace() -> Node {
        object(
            "workspace",
            &[(
                "sessions",
                Node::List(vec![object(
                    "session",
                    &[
                        ("id", Node::string("s1")),
                        ("project", Node::string("5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a")),
                        ("title", Node::string("Session")),
                        (
                            "tabs",
                            Node::List(vec![object(
                                "tab",
                                &[
                                    ("id", Node::string("t1")),
                                    ("title", Node::string("Tab")),
                                    (
                                        "placements",
                                        Node::List(vec![object(
                                            "placement",
                                            &[
                                                ("id", Node::string("p1")),
                                                ("instance", Node::string(IID)),
                                                ("surface", Node::string("main")),
                                            ],
                                        )]),
                                    ),
                                ],
                            )]),
                        ),
                    ],
                )]),
            )],
        )
    }

    #[test]
    fn presence_queries_reflect_only_ingested_confirmed_state() {
        let mut model = model();
        let worker = worker_id();
        let iid = InstanceId::new(IID).expect("iid");
        assert!(!model.has_instance(&worker, &iid), "case=before_ingest");
        assert!(!model.has_tab(&worker, "s1", "t1"));
        assert!(!model.has_placement_for(&worker, "t1", "p1", &iid));

        model
            .ingest_directory(&worker, &directory())
            .expect("directory");
        model
            .ingest_workspace(&worker, &workspace())
            .expect("workspace");
        assert!(model.has_instance(&worker, &iid), "case=present_instance");
        assert!(model.has_tab(&worker, "s1", "t1"), "case=present_tab");
        assert!(
            model.has_placement_for(&worker, "t1", "p1", &iid),
            "case=present_placement"
        );

        let absent = InstanceId::new("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa").expect("iid");
        assert!(
            !model.has_instance(&worker, &absent),
            "case=absent_instance"
        );
        assert!(!model.has_tab(&worker, "s1", "t2"), "case=wrong_tab");
        assert!(!model.has_tab(&worker, "s2", "t1"), "case=wrong_session");
        assert!(
            !model.has_placement_for(&worker, "t1", "p2", &iid),
            "case=wrong_placement"
        );
        assert!(
            !model.has_placement_for(&worker, "t2", "p1", &iid),
            "case=wrong_tab_for_placement"
        );
        assert!(
            !model.has_placement_for(&worker, "t1", "p1", &absent),
            "case=wrong_instance_for_placement"
        );

        let other = WorkerId::new("worker-b").expect("worker id");
        assert!(!model.has_instance(&other, &iid), "case=unknown_worker");
    }

    #[test]
    fn presence_queries_update_on_delta_ingestion_and_removal() {
        let mut model = model();
        let worker = worker_id();
        let iid = InstanceId::new(IID).expect("iid");
        let mut directory = directory();
        let mut workspace = workspace();
        model
            .ingest_directory(&worker, &directory)
            .expect("directory");
        model
            .ingest_workspace(&worker, &workspace)
            .expect("workspace");
        assert!(model.has_instance(&worker, &iid));
        assert!(model.has_tab(&worker, "s1", "t1"));
        assert!(model.has_placement_for(&worker, "t1", "p1", &iid));

        let remove_placement = Batch::new(vec![DeltaOp::new(
            Path::new(vec![
                Segment::key("sessions"),
                Segment::Index(0),
                Segment::key("tabs"),
                Segment::Index(0),
                Segment::key("placements"),
            ]),
            Op::Set(Node::List(vec![])),
        )]);
        apply_batch(&mut workspace, &remove_placement, &workspace_registry_v1())
            .expect("placement delta");
        model
            .ingest_workspace(&worker, &workspace)
            .expect("updated workspace");
        assert!(model.has_tab(&worker, "s1", "t1"), "case=tab_kept");
        assert!(
            !model.has_placement_for(&worker, "t1", "p1", &iid),
            "case=placement_removed"
        );

        let remove_instance = Batch::new(vec![DeltaOp::new(
            Path::root(),
            Op::MapRemove {
                key: IID.to_owned(),
            },
        )]);
        apply_batch(&mut directory, &remove_instance, &instances_registry_v1())
            .expect("directory delta");
        model
            .ingest_directory(&worker, &directory)
            .expect("updated directory");
        assert!(!model.has_instance(&worker, &iid), "case=instance_removed");
    }
}
