use tokio::sync::watch;

/// Read side of the connection-wide close flag shared by both ends.
#[derive(Clone, Debug)]
pub(crate) struct CloseSignal {
    rx: watch::Receiver<bool>,
}

impl CloseSignal {
    pub(crate) const fn new(rx: watch::Receiver<bool>) -> Self {
        Self { rx }
    }

    /// Whether either end has called `close`.
    pub(crate) fn is_closed(&self) -> bool {
        *self.rx.borrow()
    }

    /// Resolves once either end closes; never resolves if every handle that
    /// could close is gone, because dropping handles is not a close.
    pub(crate) async fn wait(&mut self) {
        let closed = self.rx.wait_for(|closed| *closed).await.is_ok();
        if !closed {
            std::future::pending::<()>().await;
        }
    }
}
