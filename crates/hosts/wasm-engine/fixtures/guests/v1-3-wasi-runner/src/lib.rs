//! Nonconforming 1.3.0 async runner fixture importing WASI; rejected
//! fail-closed by the async engine inspection.

wit_bindgen::generate!({
    world: "runner-guest-v13",
    path: "wit",
    generate_all,
});

struct Component;

impl Guest for Component {
    async fn init(_params: Vec<u8>) -> Result<(), String> {
        Ok(())
    }
    async fn load(_state: Vec<u8>) -> Result<(), String> {
        wasi::cli::exit::exit(0);
        Ok(())
    }
    async fn intent(_method: String, _payload: Vec<u8>) -> Result<(), String> {
        Ok(())
    }
    async fn state() -> Vec<u8> {
        vec![0]
    }
    async fn state_delta() -> Vec<u8> {
        Vec::new()
    }
    async fn process_event(_event: ProcEvent) -> Result<(), String> {
        Ok(())
    }
    async fn query(_method: String, _payload: Vec<u8>) -> Result<Vec<u8>, String> {
        Ok(Vec::new())
    }
}

export!(Component);
