use crate::error::CliError;
use crate::output::Output;
use lattice_link_crypto::relay_proof_decision;
use lattice_link_udp::UdpIo;
use lattice_relay_proto::{RelayServerConfig, RelayServerEngine};
use lattice_relay_udp::RelayServer;
use std::io::Write as _;
use std::net::SocketAddr;
use std::thread;
use std::time::{Duration, Instant};

const RELAY_TICK: Duration = Duration::from_millis(5);

pub(crate) fn run(listen: SocketAddr) -> Result<Output, CliError> {
    let io = UdpIo::bind(listen).map_err(|error| CliError::io(error.to_string()))?;
    let engine = RelayServerEngine::with_verifier(
        RelayServerConfig::default(),
        relay_proof_decision,
        os_nonce_fill,
    );
    let mut server = RelayServer::new(io, engine);
    let epoch = Instant::now();
    loop {
        server
            .pump(epoch.elapsed())
            .map_err(|error| CliError::io(error.to_string()))?;
        server.engine_mut().expire(epoch.elapsed());
        thread::sleep(RELAY_TICK);
    }
}

fn os_nonce_fill(out: &mut [u8; lattice_relay_proto::RELAY_NONCE_BYTES]) {
    if let Err(error) = getrandom::fill(out) {
        let mut stderr = std::io::stderr().lock();
        let _ignored = writeln!(
            stderr,
            "cli.io: operating-system entropy unavailable: {error}"
        );
        std::process::exit(1);
    }
}
