#![doc = include_str!("../README.md")]
#![forbid(unsafe_code)]

use lattice_app_guest::fs;
use lattice_app_guest::sync_state::Node;
use lattice_app_guest::time::{now_monotonic_ms, now_wall_ms};
use lattice_app_guest::{AsyncRunner, export_runner_v1_4};
use lattice_stats_common::{ProcReadings, RunnerLogic, StatsError};

const PROC_STAT: &str = "/proc/stat";
const PROC_MEMINFO: &str = "/proc/meminfo";
const PROC_LOADAVG: &str = "/proc/loadavg";

/// The worker stats runner: `lattice:app@1.4.0` adapter over [`RunnerLogic`].
#[derive(Default)]
struct StatsRunner(RunnerLogic);

impl AsyncRunner for StatsRunner {
    type Error = StatsError;

    async fn init(&mut self, _params: &[u8]) -> Result<(), StatsError> {
        let stat = fs::read_text(PROC_STAT).await.ok();
        let meminfo = fs::read_text(PROC_MEMINFO).await.ok();
        let loadavg = fs::read_text(PROC_LOADAVG).await.ok();
        self.0.init(
            now_wall_ms(),
            now_monotonic_ms(),
            ProcReadings {
                stat: stat.as_deref(),
                meminfo: meminfo.as_deref(),
                loadavg: loadavg.as_deref(),
            },
        )
    }

    async fn load(&mut self, state: &[u8]) -> Result<(), StatsError> {
        self.0.load(state)
    }

    async fn intent(&mut self, _method: &str, _payload: &[u8]) -> Result<(), StatsError> {
        Ok(())
    }

    async fn tick(&mut self) -> Result<(), StatsError> {
        let stat = fs::read_text(PROC_STAT).await.ok();
        let meminfo = fs::read_text(PROC_MEMINFO).await.ok();
        let loadavg = fs::read_text(PROC_LOADAVG).await.ok();
        self.0.tick(
            now_wall_ms(),
            now_monotonic_ms(),
            ProcReadings {
                stat: stat.as_deref(),
                meminfo: meminfo.as_deref(),
                loadavg: loadavg.as_deref(),
            },
        )
    }

    async fn state(&self) -> Node {
        self.0.state()
    }
}

export_runner_v1_4!(StatsRunner);
