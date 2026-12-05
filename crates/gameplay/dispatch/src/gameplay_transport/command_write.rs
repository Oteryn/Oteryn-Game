//! Write state of one command across a holder park (#3760).

use std::cell::Cell;
use std::future::Future;

/// How far a command got toward a durable write; it only moves forward.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum WriteState {
    /// Nothing was issued: an expired command may still be refused.
    #[default]
    Absent,
    /// A write was issued and its outcome is unknown.
    Unresolved,
    /// A write committed: the resend replays from the receipt.
    Committed,
}

tokio::task_local! {
    static COMMAND_WRITE: Cell<WriteState>;
}

/// Runs `future` with a write slot seeded by `start` and returns the slot's final state.
pub(crate) async fn with_command_write<F: Future>(
    start: WriteState,
    future: F,
) -> (F::Output, WriteState) {
    COMMAND_WRITE
        .scope(Cell::new(start), async move {
            let output = future.await;
            (output, current_write())
        })
        .await
}

/// Moves the current command's write state forward; a no-op outside a write scope.
pub(crate) fn advance_write(next: WriteState) {
    let _ = COMMAND_WRITE.try_with(|write| write.set(write.get().max(next)));
}

/// The current command's write state; `Absent` outside a write scope.
pub(crate) fn current_write() -> WriteState {
    COMMAND_WRITE.try_with(Cell::get).unwrap_or_default()
}
//! Write state of one command across a holder park (#3760).

use std::cell::Cell;
use std::future::Future;

/// How far a command got toward a durable write; it only moves forward.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum WriteState {
    /// Nothing was issued: an expired command may still be refused.
    #[default]
    Absent,
    /// A write was issued and its outcome is unknown.
    #[allow(dead_code, reason = "used by #3760 slice B/D")]
    Unresolved,
    /// A write committed: the resend replays from the receipt.
    #[allow(dead_code, reason = "used by #3760 slice B/D")]
    Committed,
}

tokio::task_local! {
    static COMMAND_WRITE: Cell<WriteState>;
}

/// Runs `future` with a write slot seeded by `start` and returns the slot's final state.
pub(crate) async fn with_command_write<F: Future>(
    start: WriteState,
    future: F,
) -> (F::Output, WriteState) {
    COMMAND_WRITE
        .scope(Cell::new(start), async move {
            let output = future.await;
            (output, current_write())
        })
        .await
}

/// Moves the current command's write state forward; a no-op outside a write scope.
#[allow(dead_code, reason = "used by #3760 slice B/D")]
pub(crate) fn advance_write(next: WriteState) {
    let _ = COMMAND_WRITE.try_with(|write| write.set(write.get().max(next)));
}

/// The current command's write state; `Absent` outside a write scope.
pub(crate) fn current_write() -> WriteState {
    COMMAND_WRITE.try_with(Cell::get).unwrap_or_default()
}
