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
