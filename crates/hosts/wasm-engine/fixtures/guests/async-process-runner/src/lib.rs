//! Conforming `lattice:app@1.3.0` async runner fixture importing and calling
//! the legacy `process-host` interface.

use lattice_app_guest::process::{self, Size};
use lattice_app_guest::sync_state::Node;
use lattice_app_guest::{AsyncRunner, ProcRef};

#[derive(Default)]
struct Component {
    proc: Option<ProcRef>,
}

impl AsyncRunner for Component {
    type Error = String;

    async fn init(&mut self, _params: &[u8]) -> Result<(), Self::Error> {
        Ok(())
    }

    async fn load(&mut self, _state: &[u8]) -> Result<(), Self::Error> {
        Ok(())
    }

    async fn intent(&mut self, method: &str, _payload: &[u8]) -> Result<(), Self::Error> {
        if method == "spawn" {
            let proc = process::spawn("shell", Size { cols: 80, rows: 24 })
                .map_err(|error| format!("{error:?}"))?;
            self.proc = Some(proc);
        }
        Ok(())
    }

    async fn state(&self) -> Node {
        Node::string("async-process-runner")
    }

    async fn query(&mut self, method: &str, _payload: &[u8]) -> Result<Vec<u8>, Self::Error> {
        if method == "proc" {
            return Ok(self
                .proc
                .as_ref()
                .map(|proc| format!("{}:{}", proc.proc, proc.epoch))
                .unwrap_or_default()
                .into_bytes());
        }
        Ok(Vec::new())
    }
}

lattice_app_guest::export_runner_v1_3!(Component);
