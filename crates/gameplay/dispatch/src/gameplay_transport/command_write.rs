//! Receipt facts carried through command issuance, holder waits and wake exits.

#[cfg(test)]
use std::{cell::Cell, future::Future};

#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::command_write::{
    CURSOR_READ_REFUSED, CURSOR_READ_STALLED, TIMEOUT_USE_CURSOR, UseWriterPause, test_use_writer,
    with_lost_use_ack, with_use_writer_pause,
};

pub use oteryn_gameplay_dispatch_core::gameplay_transport::command_write::{
    PendingCommand, ReceiptOutcome, ReceiptReadFailure,
};

pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::command_write::{
    WriteState, current_write, database_unreadable, record_committed, record_house_commit_issue,
    record_read_failed, record_unresolved, record_use_error, unresolved_write,
    with_command_identity, with_command_write, with_wire_identity,
};

pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::command_write::{
    current_command, forget_failed_read, park_unsaved_corpse, prewrite_checkout_parked,
    record_definitive_refusal, record_prewrite_read_error, repeat_cancelled_read,
};

#[cfg(test)]
pub(crate) async fn with_cursor_read_timeout<F: Future>(action: F) -> (F::Output, bool) {
    TIMEOUT_USE_CURSOR
        .scope(
            Cell::new(true),
            CURSOR_READ_REFUSED.scope(
                Cell::new(false),
                CURSOR_READ_STALLED.scope(Cell::new(false), async {
                    let output = action.await;
                    (
                        output,
                        CURSOR_READ_REFUSED.with(Cell::get) && CURSOR_READ_STALLED.with(Cell::get),
                    )
                }),
            ),
        )
        .await
}

#[cfg(test)]
pub(crate) async fn test_use_cursor_read<F: Future>(read: F) -> F::Output {
    if TIMEOUT_USE_CURSOR.try_with(|armed| armed.replace(false)) == Ok(true) {
        let (output, stalled) = crate::durability::with_stalled_commit_response(read).await;
        CURSOR_READ_STALLED.with(|seen| seen.set(stalled));
        output
    } else {
        read.await
    }
}
