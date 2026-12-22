use std::future::Future;

use tokio::signal::unix::{self, SignalKind};

/// Resolves on SIGTERM or SIGINT.
///
/// The handlers are registered when this function is called, not when the
/// returned future is first polled. A process can therefore announce that it
/// has started and still receive SIGTERM as a graceful-shutdown request.
pub fn signal() -> impl Future<Output = ()> {
    let mut terminate =
        unix::signal(SignalKind::terminate()).expect("SIGTERM handler must install");
    let mut interrupt = unix::signal(SignalKind::interrupt()).expect("SIGINT handler must install");
    async move {
        tokio::select! {
            _ = terminate.recv() => {}
            _ = interrupt.recv() => {}
        }
    }
}
