//! Nonconforming-for-recovery `lattice:app@1.3.0` async runner fixture whose
//! `load` always errors and whose `loop` intent traps.

use lattice_app_guest::AsyncRunner;
use lattice_app_guest::sync_state::Node;

#[derive(Default)]
struct Component;

impl AsyncRunner for Component {
    type Error = String;

    async fn init(&mut self, _params: &[u8]) -> Result<(), Self::Error> {
        Ok(())
    }

    async fn load(&mut self, _state: &[u8]) -> Result<(), Self::Error> {
        Err("load failed".to_owned())
    }

    async fn intent(&mut self, method: &str, _payload: &[u8]) -> Result<(), Self::Error> {
        if method == "loop" {
            let mut n = 0_u64;
            loop {
                n = n.wrapping_add(1);
                core::hint::black_box(n);
            }
        }
        Ok(())
    }

    async fn state(&self) -> Node {
        Node::string("async-recovery-fail-runner")
    }

    async fn query(&mut self, _method: &str, _payload: &[u8]) -> Result<Vec<u8>, Self::Error> {
        Ok(Vec::new())
    }
}

lattice_app_guest::export_runner_v1_3!(Component);
