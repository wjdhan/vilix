//! Utilities for declaring an async (usually debounced) hook

use std::time::Duration;

use futures_executor::block_on;
use tokio::sync::mpsc::{self, error::TrySendError, Sender};
use tokio::time::Instant;

/// Async hooks provide a convenient framework for implementing (debounced)
/// async event handlers. Most synchronous event hooks will likely need to
/// debounce their events, coordinate multiple different hooks and potentially
/// track some state. `AsyncHooks` facilitate these use cases by running as
/// a background tokio task that waits for events (usually an enum) to be
/// sent through a channel.
pub trait AsyncHook: Sync + Send + 'static + Sized {
    type Event: Sync + Send + 'static;
    /// Called immediately whenever an event is received, this function can
    /// consume the event immediately or debounce it. In case of debouncing,
    /// it can either define a new debounce timeout or continue the current one
    fn handle_event(&mut self, event: Self::Event, timeout: Option<Instant>) -> Option<Instant>;

    /// Called whenever the debounce timeline is reached
    fn finish_debounce(&mut self);

    fn spawn(self) -> mpsc::Sender<Self::Event> {
        // the capacity doesn't matter too much here, unless the cpu is totally overwhelmed
        // the cap will never be reached since we always immediately drain the channel
        // so it should only be reached in case of total CPU overload.
        // However, a bounded channel is much more efficient so it's nice to use here
        let (tx, rx) = mpsc::channel(128);
        // only spawn worker if we are inside runtime to avoid having to spawn a runtime for unrelated unit tests
        if tokio::runtime::Handle::try_current().is_ok() {
            tokio::spawn(run(self, rx));
        }
        tx
    }
}

async fn run<Hook: AsyncHook>(mut hook: Hook, mut rx: mpsc::Receiver<Hook::Event>) {
    let mut deadline = None;
    loop {
        let event = match deadline {
            Some(deadline_) => {
                let res = tokio::time::timeout_at(deadline_, rx.recv()).await;
                match res {
                    Ok(event) => event,
                    Err(_) => {
                        hook.finish_debounce();
                        deadline = None;
                        continue;
                    }
                }
            }
            None => rx.recv().await,
        };
        let Some(event) = event else {
            break;
        };
        deadline = hook.handle_event(event, deadline);
    }
}

pub fn send_blocking<T>(tx: &Sender<T>, data: T) {
    // block_on has some overhead and in practice the channel should basically
    // never be full anyway so first try sending without blocking
    if let Err(TrySendError::Full(data)) = tx.try_send(data) {
        // set a timeout so that we just drop a message instead of freezing the editor in the worst case
        //
        // The caller is not suspended while this waits, so the wait must not
        // depend on the cooperative budget of the task that calls: once that
        // is used up, the send and its timeout would stay pending however
        // often they are polled, and this would poll them forever.
        let send = tx.send_timeout(data, Duration::from_millis(10));
        let _ = block_on(tokio::task::unconstrained(send));
    }
}

#[cfg(test)]
mod tests {
    use std::task::Poll;

    use tokio::sync::mpsc;

    use super::send_blocking;

    /// A task that has used up Tokio's cooperative budget gets `Pending` from
    /// every Tokio resource until it yields. `send_blocking` does not yield:
    /// on a full channel it must still give up after its timeout instead of
    /// polling the send forever.
    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    async fn send_blocking_returns_on_a_full_channel_when_the_task_has_no_budget_left() {
        let (full, _kept) = mpsc::channel(1);
        full.try_send(0).unwrap();

        // more ready messages than a task may take before it has to yield
        let (tx, mut ready) = mpsc::unbounded_channel();
        for message in 0..1024 {
            tx.send(message).unwrap();
        }
        std::future::poll_fn(|cx| {
            while let Poll::Ready(Some(_)) = ready.poll_recv(cx) {}
            assert!(!ready.is_empty(), "the budget is not used up");
            send_blocking(&full, 1);
            Poll::Ready(())
        })
        .await;
    }
}
