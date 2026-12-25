//! Receipt facts carried through command issuance, holder waits and wake exits.

use crate::foundation::{CommandId, CommandRef, GameSessionId};
use oteryn_protocol_oteryn::ClientCommandView;
use sha2::{Digest, Sha256};
use std::{cell::Cell, future::Future};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReceiptReadFailure {
    Unavailable,
    Deadline,
    RetrySql,
    RetainedOwner,
}

/// Identifies the original reservation. The ledger holds the exact original
/// bytes and the receipt owner. The fingerprint verifies that the wake is for
/// those bytes without copying the payload into a parked command frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PendingCommand {
    reference: CommandRef,
    command_type: u32,
    wire_digest: [u8; 32],
}

impl PendingCommand {
    pub(crate) fn from_wire(
        session: GameSessionId,
        command: ClientCommandView<'_>,
    ) -> Option<Self> {
        let id = CommandId::new(command.command_id).ok()?;
        Some(Self {
            reference: CommandRef::new(session, id),
            command_type: command.command_type,
            wire_digest: Sha256::digest(command.payload).into(),
        })
    }

    pub(crate) fn matches(self, session: GameSessionId, command: ClientCommandView<'_>) -> bool {
        Self::from_wire(session, command) == Some(self)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReceiptOutcome<T = ()> {
    NotIssued,
    ReceiptReadFailed(ReceiptReadFailure),
    IssuedUnknown(PendingCommand),
    Committed(T),
}

pub(crate) type WriteState = ReceiptOutcome;

impl<T> ReceiptOutcome<T> {
    /// The sole constructor for a command with affirmative evidence of no issue.
    pub(crate) fn not_issued() -> Self {
        Self::NotIssued
    }

    pub(crate) fn is_not_issued(&self) -> bool {
        matches!(self, Self::NotIssued)
    }

    pub(crate) fn into_result(self) -> Result<T, WriteState> {
        match self {
            Self::NotIssued => Err(WriteState::not_issued()),
            Self::ReceiptReadFailed(error) => Err(WriteState::ReceiptReadFailed(error)),
            Self::IssuedUnknown(command) => Err(WriteState::IssuedUnknown(command)),
            Self::Committed(value) => Ok(value),
        }
    }

    pub(crate) fn map<R>(self, map: impl FnOnce(T) -> R) -> ReceiptOutcome<R> {
        match self {
            Self::NotIssued => ReceiptOutcome::not_issued(),
            Self::ReceiptReadFailed(error) => ReceiptOutcome::ReceiptReadFailed(error),
            Self::IssuedUnknown(command) => ReceiptOutcome::IssuedUnknown(command),
            Self::Committed(value) => ReceiptOutcome::Committed(map(value)),
        }
    }
}

impl WriteState {
    pub(crate) fn has_issued_write(self) -> bool {
        matches!(self, Self::IssuedUnknown(_) | Self::Committed(()))
    }

    pub(crate) fn observe(self, observation: Self) -> Self {
        match self {
            Self::NotIssued => observation,
            Self::ReceiptReadFailed(_) => match observation {
                Self::NotIssued => self,
                Self::ReceiptReadFailed(_) | Self::IssuedUnknown(_) | Self::Committed(()) => {
                    observation
                }
            },
            Self::IssuedUnknown(_) => match observation {
                Self::NotIssued | Self::ReceiptReadFailed(_) | Self::IssuedUnknown(_) => self,
                Self::Committed(()) => observation,
            },
            Self::Committed(()) => self,
        }
    }
}

tokio::task_local! {
    static COMMAND_WRITE: Cell<WriteState>;
    static PREWRITE_CHECKOUT: Cell<bool>;
    static COMMAND_IDENTITY: PendingCommand;
}

/// The wrappers box the command first (`crate::durability::with_holder_deadline`).
pub(crate) fn with_command_identity<F: Future>(
    identity: PendingCommand,
    future: F,
) -> impl Future<Output = F::Output> {
    COMMAND_IDENTITY.scope(identity, Box::pin(future))
}

pub(crate) fn with_command_write<F: Future>(
    start: WriteState,
    future: F,
) -> impl Future<Output = (F::Output, WriteState)> {
    let future = Box::pin(super::use_admission::with_use_attempt(future));
    COMMAND_WRITE.scope(Cell::new(start), async move {
        let output = PREWRITE_CHECKOUT.scope(Cell::new(false), future).await;
        (output, current_write())
    })
}

/// Record provenance and report whether the issued outcome remains unknown.
pub(crate) fn record_use_error(error: &crate::durability::DurabilityError) -> bool {
    use crate::durability::DurabilityError as E;
    match error {
        E::CommitOutcomeUnknown
        | E::RootPassDeadlineExceeded
        | E::RootTaskFailed
        | E::InvalidStoredState => {
            record_unresolved();
            true
        }
        E::Unavailable | E::RootNotReady | E::HolderBusy(_) => {
            record_read_failed();
            false
        }
        _ => false,
    }
}

/// Whether a read before any write failed because the database could not serve it now. The rows
/// are not at fault, so the player is told that the server is busy and not that the request is
/// wrong. A failure that repeating cannot change keeps the answer of its command.
pub(crate) fn database_unreadable(error: &crate::durability::DurabilityError) -> bool {
    use crate::durability::{DurabilityError as E, SqlxFailureClass as C};
    error.is_holder_unavailable()
        || matches!(
            error,
            E::Unavailable
                | E::RootPassDeadlineExceeded
                | E::Database(
                    C::RetryableStatement
                        | C::Deadlock
                        | C::ServerCondition
                        | C::Transport
                        | C::Pool
                )
        )
}

/// A cancelled statement of a read proves nothing about its receipt. Let the caller's
/// retry budget repeat it like a holder that was not ready. Only for read-only passes.
pub(super) fn repeat_cancelled_read(
    error: crate::durability::DurabilityError,
) -> crate::durability::DurabilityError {
    use crate::durability::{DurabilityError as E, SqlxFailureClass};
    match error {
        E::Database(SqlxFailureClass::RetryableStatement) => E::RootNotReady,
        error => error,
    }
}

pub(crate) fn record_read_failed() {
    #[cfg(test)]
    let _ = CURSOR_READ_REFUSED.try_with(|seen| seen.set(true));
    advance_write(WriteState::ReceiptReadFailed(
        ReceiptReadFailure::Unavailable,
    ));
}

/// The attempt that recorded this failed read issued nothing and is repeated from its start.
pub(super) fn forget_failed_read() {
    let _ = COMMAND_WRITE.try_with(|write| {
        if matches!(write.get(), WriteState::ReceiptReadFailed(_)) {
            write.set(WriteState::not_issued());
        }
    });
}

/// A USE takes a corpse whose loot is not saved yet. The save needs the lane which this attempt
/// holds, so the attempt gives way and is tried again inside its command time. After a pass that
/// did not end as a read the caller's rejection stands, because it must not run twice.
pub(super) fn park_unsaved_corpse() {
    crate::durability::note_refused_lane_wait();
    if current_write().is_not_issued()
        && let Some(busy) = crate::durability::checkout_refusal_ended_attempt(false)
    {
        super::park_command(busy);
    }
}

pub(super) fn record_prewrite_read_error(error: &crate::durability::DurabilityError) {
    if let Some(busy) = super::checkout_outcome(error) {
        let _ = PREWRITE_CHECKOUT.try_with(|parked| parked.set(true));
        super::park_command(busy);
    } else {
        record_read_failed();
    }
}

pub(super) fn prewrite_checkout_parked() -> bool {
    PREWRITE_CHECKOUT.try_with(Cell::get).unwrap_or(false)
}

pub(crate) fn record_committed() {
    advance_write(WriteState::Committed(()));
}

/// The owner has proved rollback and will return its terminal refusal.
pub(super) fn record_definitive_refusal() {
    let _ = COMMAND_WRITE.try_with(|write| {
        if matches!(write.get(), WriteState::IssuedUnknown(_)) {
            write.set(WriteState::not_issued());
        }
    });
}

pub(crate) fn record_unresolved() {
    if let Some(state) = unresolved_write() {
        advance_write(state);
    }
}

pub(crate) fn record_house_commit_issue(reference: CommandRef) {
    if COMMAND_IDENTITY.try_with(|pending| pending.reference == reference) == Ok(true) {
        record_unresolved();
    }
}

/// The wire command whose attempt runs now. A parked command keeps it over its repeats.
pub(super) fn current_command() -> Option<CommandRef> {
    COMMAND_IDENTITY.try_with(|pending| pending.reference).ok()
}

pub(crate) fn unresolved_write() -> Option<WriteState> {
    COMMAND_IDENTITY
        .try_with(|pending| WriteState::IssuedUnknown(*pending))
        .ok()
}

fn advance_write(next: WriteState) {
    let _ = COMMAND_WRITE.try_with(|write| write.set(write.get().observe(next)));
}

pub(crate) fn current_write() -> WriteState {
    match COMMAND_WRITE.try_with(Cell::get) {
        Ok(write) => write,
        Err(_) => WriteState::not_issued(),
    }
}

pub(crate) async fn with_wire_identity<F: Future>(
    session: GameSessionId,
    command: ClientCommandView<'_>,
    future: F,
) -> F::Output {
    match PendingCommand::from_wire(session, command) {
        Some(identity) => with_command_identity(identity, future).await,
        None => future.await,
    }
}

#[cfg(test)]
tokio::task_local! {
    static LOSE_USE_ACK: Cell<bool>;
}

#[cfg(test)]
pub(crate) async fn with_lost_use_ack<F: Future>(action: F) -> F::Output {
    LOSE_USE_ACK.scope(Cell::new(true), action).await
}

/// Scope the existing transport fault to the writer, after all route reads.
#[cfg(test)]
pub(crate) async fn test_use_writer<F: Future>(writer: F) -> F::Output {
    if let Ok(pause) = USE_WRITER_PAUSE.try_with(std::sync::Arc::clone)
        && pause.armed.swap(false, std::sync::atomic::Ordering::AcqRel)
    {
        pause.ready.notify_one();
        pause.resume.notified().await;
    }
    if LOSE_USE_ACK.try_with(|armed| armed.replace(false)) == Ok(true) {
        crate::durability::with_stalled_commit_response(writer)
            .await
            .0
    } else {
        writer.await
    }
}

#[cfg(test)]
tokio::task_local! {
    static TIMEOUT_USE_CURSOR: Cell<bool>;
    static CURSOR_READ_REFUSED: Cell<bool>;
    static CURSOR_READ_STALLED: Cell<bool>;
}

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

#[cfg(test)]
pub(crate) struct UseWriterPause {
    pub ready: tokio::sync::Notify,
    pub resume: tokio::sync::Notify,
    pub armed: std::sync::atomic::AtomicBool,
}
#[cfg(test)]
tokio::task_local! { static USE_WRITER_PAUSE: std::sync::Arc<UseWriterPause>; }
#[cfg(test)]
pub(crate) async fn with_use_writer_pause<F: Future>(
    pause: std::sync::Arc<UseWriterPause>,
    action: F,
) -> F::Output {
    USE_WRITER_PAUSE.scope(pause, action).await
}
