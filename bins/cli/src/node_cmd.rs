use crate::error::{CliError, node_start_error};
use crate::output::Output;
use lattice_node::{NodeOptions, NodeRuntime};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::thread;

pub(crate) fn run(
    data_dir: Option<PathBuf>,
    bind: SocketAddr,
    relay: SocketAddr,
) -> Result<Output, CliError> {
    let data_dir = crate::resolve_data_dir(data_dir)?;
    let options = NodeOptions::new(data_dir, bind, relay);
    let mut node = NodeRuntime::start(&options).map_err(node_start_error)?;
    node.serve_testkit().map_err(node_start_error)?;
    loop {
        thread::park();
    }
}
