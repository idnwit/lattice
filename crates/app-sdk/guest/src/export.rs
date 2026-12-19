/// Exports the [`Runner`](crate::Runner) type `$runner` as the `runner` world.
///
/// Invoke it once, at the root of a `cdylib` app crate built for
/// `wasm32-unknown-unknown`. The expansion emits the component exports and
/// the world's component-type section; the app crate writes no unsafe code.
#[macro_export]
macro_rules! export_runner {
    ($runner:ty) => {
        const _: () = {
            type LatticeRunnerExport = $crate::__private::RunnerExport<$runner>;
            $crate::__private::runner::export_runner_world!(
                LatticeRunnerExport with_types_in $crate::__private::runner
            );
        };
    };
}

/// Exports the [`Viewer`](crate::Viewer) type `$viewer` as the `viewer` world.
///
/// Invoke it once, at the root of a `cdylib` app crate built for
/// `wasm32-unknown-unknown`. The expansion emits the component exports and
/// the world's component-type section; the app crate writes no unsafe code.
#[macro_export]
macro_rules! export_viewer {
    ($viewer:ty) => {
        const _: () = {
            type LatticeViewerExport = $crate::__private::ViewerExport<$viewer>;
            $crate::__private::viewer::export_viewer_world!(
                LatticeViewerExport with_types_in $crate::__private::viewer
            );
        };
    };
}

/// Exports the [`Runner`](crate::Runner) type `$runner` as the 1.1.0 runner
/// world, including `state-delta`, `process-event`, and `query`.
#[macro_export]
macro_rules! export_runner_v1_1 {
    ($runner:ty) => {
        const _: () = {
            type LatticeRunnerV1_1Export = $crate::__private::RunnerExportV1_1<$runner>;
            $crate::__private::runner_v1_1::export_runner_v1_1_world!(
                LatticeRunnerV1_1Export with_types_in $crate::__private::runner_v1_1
            );
        };
    };
}

/// Alias of [`export_runner_v1_1!`].
#[macro_export]
macro_rules! export_runner_1_1 {
    ($runner:ty) => {
        $crate::export_runner_v1_1!($runner);
    };
}

/// Exports the [`Viewer`](crate::Viewer) type `$viewer` as the 1.1.0 viewer
/// world, including `settings-changed` and `query-result`.
#[macro_export]
macro_rules! export_viewer_v1_1 {
    ($viewer:ty) => {
        const _: () = {
            type LatticeViewerV1_1Export = $crate::__private::ViewerExportV1_1<$viewer>;
            $crate::__private::viewer_v1_1::export_viewer_v1_1_world!(
                LatticeViewerV1_1Export with_types_in $crate::__private::viewer_v1_1
            );
        };
    };
}

/// Alias of [`export_viewer_v1_1!`].
#[macro_export]
macro_rules! export_viewer_1_1 {
    ($viewer:ty) => {
        $crate::export_viewer_v1_1!($viewer);
    };
}

/// Exports the [`Runner`](crate::Runner) type `$runner` as the 1.2.0 runner
/// world with the runner-only `fs-host` import.
#[macro_export]
macro_rules! export_runner_v1_2 {
    ($runner:ty) => {
        const _: () = {
            type LatticeRunnerV1_2Export = $crate::__private::RunnerExportV1_2<$runner>;
            $crate::__private::runner_v1_2::export_runner_v1_2_world!(
                LatticeRunnerV1_2Export with_types_in $crate::__private::runner_v1_2
            );
        };
    };
}

/// Alias of [`export_runner_v1_2!`].
#[macro_export]
macro_rules! export_runner_1_2 {
    ($runner:ty) => {
        $crate::export_runner_v1_2!($runner);
    };
}

/// Exports the [`Viewer`](crate::Viewer) type `$viewer` as the 1.2.0 viewer
/// world, unchanged from 1.1.0.
#[macro_export]
macro_rules! export_viewer_v1_2 {
    ($viewer:ty) => {
        const _: () = {
            type LatticeViewerV1_2Export = $crate::__private::ViewerExportV1_2<$viewer>;
            $crate::__private::viewer_v1_2::export_viewer_v1_2_world!(
                LatticeViewerV1_2Export with_types_in $crate::__private::viewer_v1_2
            );
        };
    };
}

/// Alias of [`export_viewer_v1_2!`].
#[macro_export]
macro_rules! export_viewer_1_2 {
    ($viewer:ty) => {
        $crate::export_viewer_v1_2!($viewer);
    };
}

/// Exports the [`AsyncRunner`](crate::AsyncRunner) type `$runner` as the
/// 1.3.0 async runner world with `fs` and `net` capability imports.
#[macro_export]
macro_rules! export_runner_v1_3 {
    ($runner:ty) => {
        const _: () = {
            type LatticeRunnerV1_3Export = $crate::__private::RunnerExportV1_3<$runner>;
            $crate::__private::runner_v1_3::export_runner_v1_3_world!(
                LatticeRunnerV1_3Export with_types_in $crate::__private::runner_v1_3
            );
        };
    };
}

/// Alias of [`export_runner_v1_3!`].
#[macro_export]
macro_rules! export_runner_1_3 {
    ($runner:ty) => {
        $crate::export_runner_v1_3!($runner);
    };
}

/// Exports the [`Viewer`](crate::Viewer) type `$viewer` as the 1.3.0 viewer
/// world, unchanged from 1.2.0.
#[macro_export]
macro_rules! export_viewer_v1_3 {
    ($viewer:ty) => {
        const _: () = {
            type LatticeViewerV1_3Export = $crate::__private::ViewerExportV1_3<$viewer>;
            $crate::__private::viewer_v1_3::export_viewer_v1_3_world!(
                LatticeViewerV1_3Export with_types_in $crate::__private::viewer_v1_3
            );
        };
    };
}

/// Alias of [`export_viewer_v1_3!`].
#[macro_export]
macro_rules! export_viewer_1_3 {
    ($viewer:ty) => {
        $crate::export_viewer_v1_3!($viewer);
    };
}

/// Exports the [`AsyncRunner`](crate::AsyncRunner) type `$runner` as the
/// 1.4.0 async runner world with `timer-host` and `tick`.
#[macro_export]
macro_rules! export_runner_v1_4 {
    ($runner:ty) => {
        const _: () = {
            type LatticeRunnerV1_4Export = $crate::__private::RunnerExportV1_4<$runner>;
            $crate::__private::runner_v1_4::export_runner_v1_4_world!(
                LatticeRunnerV1_4Export with_types_in $crate::__private::runner_v1_4
            );
        };
    };
}

/// Alias of [`export_runner_v1_4!`].
#[macro_export]
macro_rules! export_runner_1_4 {
    ($runner:ty) => {
        $crate::export_runner_v1_4!($runner);
    };
}

/// Exports the [`Viewer`](crate::Viewer) type `$viewer` as the 1.4.0 viewer
/// world, unchanged from 1.3.0.
#[macro_export]
macro_rules! export_viewer_v1_4 {
    ($viewer:ty) => {
        const _: () = {
            type LatticeViewerV1_4Export = $crate::__private::ViewerExportV1_4<$viewer>;
            $crate::__private::viewer_v1_4::export_viewer_v1_4_world!(
                LatticeViewerV1_4Export with_types_in $crate::__private::viewer_v1_4
            );
        };
    };
}

/// Alias of [`export_viewer_v1_4!`].
#[macro_export]
macro_rules! export_viewer_1_4 {
    ($viewer:ty) => {
        $crate::export_viewer_v1_4!($viewer);
    };
}
