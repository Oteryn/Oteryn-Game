//! Names the check that refused one quest USE.

use crate::durability::character_progression::CharacterProgressionError;
use crate::durability::quest_state::QuestTransitionOutcome;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::UseOutcome;
use oteryn_protocol_oteryn::world_object::UseDisposition;
use std::cell::Cell;
use std::panic::Location;

pub type Site = &'static Location<'static>;

tokio::task_local! {
    static REFUSED_AT: Cell<Option<Site>>;
    static REFUSED_FOR: std::cell::RefCell<Option<String>>;
}

/// Keeps why the durable transition did not commit: the refusal, or only the name of the error.
pub fn note_unpaid(outcome: &Result<QuestTransitionOutcome, CharacterProgressionError>) {
    let cause = match outcome {
        Ok(QuestTransitionOutcome::Refused(refusal)) => format!("{refusal:?}"),
        Ok(QuestTransitionOutcome::ObligationClosed) => "ObligationClosed".to_owned(),
        Ok(_) => return,
        Err(error) => format!("{error:?}")
            .split(|letter: char| !letter.is_ascii_alphanumeric())
            .next()
            .unwrap_or_default()
            .to_owned(),
    };
    let _ = REFUSED_FOR.try_with(|last| last.replace(Some(cause)));
}

/// Names the storage error that ended a durable commit. A STEP holds the spell lane, so its
/// writer has one attempt at the holder. A busy holder keeps the STEP at its quest phase: the
/// drain waits outside the lane and runs the same STEP again. Without the flag the player stays
/// on the tile with an unsettled callback.
pub fn note_unavailable(error: &crate::durability::DurabilityError, step: bool) {
    use oteryn_gameplay_dispatch_core::gameplay_transport::{
        durability_error_token, flag_checkout_ref,
    };
    let _ = REFUSED_FOR.try_with(|last| last.replace(Some(durability_error_token(error).into())));
    if step {
        flag_checkout_ref(error);
    }
}

/// The refusal of the calling check.
#[track_caller]
pub fn refused() -> UseDisposition {
    let site = Location::caller();
    let _ = REFUSED_AT.try_with(|last| last.set(Some(site)));
    UseDisposition::Rejected
}

/// Runs one quest STEP and names the check that refused it. A STEP over a tile of a stage the
/// player is not at is the ordinary walk and stays without a line.
pub async fn name_quest_step<T>(
    key: &str,
    durable: bool,
    operation: impl Future<Output = (UseDisposition, T)>,
) -> (UseDisposition, T) {
    let ((result, rest), site, cause) = REFUSED_AT
        .scope(
            Cell::new(None),
            REFUSED_FOR.scope(std::cell::RefCell::new(None), async {
                let ended = operation.await;
                (
                    ended,
                    REFUSED_AT.with(Cell::get),
                    REFUSED_FOR.with(std::cell::RefCell::take),
                )
            }),
        )
        .await;
    if durable
        && matches!(
            result,
            UseDisposition::Rejected | UseDisposition::StaleState
        )
        && cause.as_deref() != Some("StageMismatch")
    {
        let at = site.map_or_else(
            || "unnamed".to_owned(),
            |site| format!("{}:{}", site.file(), site.line()),
        );
        oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(&format!(
            "event=quest_step_refused key={key} at={at} cause={}",
            cause.as_deref().unwrap_or("none")
        ));
    }
    (result, rest)
}

/// The answer to a USE that ends before its callback starts, and where it ended.
#[track_caller]
pub fn unstarted_use(command_id: u64) -> UseOutcome {
    let site = std::panic::Location::caller();
    oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(&format!(
        "event=quest_use_unstarted command_id={command_id} at={}:{}",
        site.file(),
        site.line()
    ));
    UseOutcome::rejected()
}

/// Once a callback starts a bounded commit whose result drives publication,
/// keep its reserved world state alive until that result is resolved.
pub async fn finish_quest_use(
    deadline: tokio::time::Instant,
    publication: &std::sync::atomic::AtomicBool,
    key: &str,
    operation: impl Future<Output = UseDisposition>,
) -> UseDisposition {
    let mut operation = Box::pin(REFUSED_AT.scope(
        Cell::new(None),
        REFUSED_FOR.scope(std::cell::RefCell::new(None), async {
            let result = operation.await;
            (
                result,
                REFUSED_AT.with(Cell::get),
                REFUSED_FOR.with(std::cell::RefCell::take),
            )
        }),
    ));
    let (result, site, cause) = match tokio::time::timeout_at(deadline, operation.as_mut()).await {
        Ok(ended) => ended,
        Err(_) if publication.load(std::sync::atomic::Ordering::Relaxed) => operation.await,
        Err(_) => (UseDisposition::Rejected, None, None),
    };
    if result == UseDisposition::Rejected {
        let at = site.map_or_else(
            || "unnamed".to_owned(),
            |site| format!("{}:{}", site.file(), site.line()),
        );
        oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(&format!(
            "event=quest_use_refused key={key} at={at} cause={}",
            cause.as_deref().unwrap_or("none")
        ));
    }
    result
}

#[cfg(test)]
mod tests {
    use super::note_unavailable;
    use crate::durability::DurabilityError;
    use oteryn_gameplay_dispatch_core::gameplay_transport::without_holder_wait;

    #[tokio::test]
    async fn only_a_step_that_met_a_busy_holder_is_run_again() {
        for (error, step, again) in [
            (DurabilityError::RootNotReady, true, true),
            (DurabilityError::RootNotReady, false, false),
            (DurabilityError::CommitOutcomeUnknown, true, false),
        ] {
            let attempt = without_holder_wait(async {
                note_unavailable(&error, step);
                Ok(())
            })
            .await;
            assert_eq!(attempt.is_err(), again, "{error:?} step={step}");
        }
    }
}
