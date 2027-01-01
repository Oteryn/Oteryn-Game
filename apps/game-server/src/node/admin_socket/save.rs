//! `world.save_now`: make everything that happened in this node's Channels durable, and for a
//! drained World issue the host drain receipt of ADM-03.
//!
//! The save runs before the write connection is taken, because the saver needs that connection.
//! The receipt is written only after the whole save is known to be durable. A node saves
//! all its Channels with one command, so a World on several nodes takes one for each node. The host
//! drain receipt names the first Channel: it is given only for an empty World whose every Channel
//! here is saved.
use super::{
    Attempt, CheckoutOutcome, DurabilityRoot, PgConnection, Reply, Request, Scope, Validated,
    Value, attempt_error, begin_semantic_transaction, check_custody, check_expiry,
    lock_effect_attempt, messages, raid::auth_error, read_error, refused, write_error,
};
use crate::gameplay_transport::channel_journal::SavedAll;
use oteryn_admin_contracts::{ErrorCode as E, NodeResult, Operation, ReadParams, SaveReceipt};
use oteryn_gameplay_durability::admin_effects::authorize_effect;
use std::{future::Future, time::Duration};
use tokio::time::Instant;

/// The most time that the save may take. The usual one takes some milliseconds.
const SAVED_WITHIN: Duration = Duration::from_millis(2_500);
/// The most time of the question whether the command may run at all.
const ASKED_WITHIN: Duration = Duration::from_millis(500);
/// The most time of the whole command. The agent waits for five seconds.
pub(super) const COMMAND_WITHIN: Duration = Duration::from_millis(4_500);

/// What the save before the command has proven.
#[derive(Clone, Copy)]
pub(super) enum Flushed {
    /// Everything up to this moment is durable.
    UpTo(Instant),
    /// The Channel writes every action at once. Only the positions of players in the game are not
    /// written yet.
    WrittenAtOnce,
}

/// Whether this command is registered, authorized and still open. It is asked before the save, in
/// a transaction of its own that keeps nothing; the command proves all of it again when it runs.
pub(super) async fn may_run(root: &DurabilityRoot, scope: &Scope<'_>, input: &Validated) -> bool {
    let CheckoutOutcome::Acquired(mut holder) = root.checkout_ready().checkout_outcome() else {
        return false;
    };
    let deadline = Instant::now() + ASKED_WITHIN;
    let Ok(mut tx) = begin_semantic_transaction(&mut holder, deadline).await else {
        return false;
    };
    let request = &input.envelope.request;
    let asked = async {
        sqlx::query("SET LOCAL lock_timeout = '100ms';")
            .execute(&mut *tx)
            .await
            .map_err(read_error)?;
        let request_json = serde_json::to_value(request).map_err(|_| refused(E::AdmInternal))?;
        let attempt = lock_effect_attempt(&mut tx, &request_json, &input.envelope.agent_id)
            .await
            .map_err(attempt_error)?;
        check_custody(&mut tx, scope).await?;
        check_expiry(&mut tx, &request.expires_at).await?;
        authorize(&mut tx, request, &request_json, attempt).await?;
        let answered: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM admin_node_receipts
                           WHERE operation_id=$1::text::uuid OR request_id=$2::text::uuid)
                 OR EXISTS(SELECT 1 FROM admin_command_claims
                           WHERE operation_id=$1::text::uuid OR request_id=$2::text::uuid)",
        )
        .bind(&request.admin_operation_id)
        .bind(&request.request_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(read_error)?;
        Ok::<_, Reply>(!answered)
    };
    let open = matches!(tokio::time::timeout_at(deadline, asked).await, Ok(Ok(true)));
    tx.rollback().await.is_ok() && open
}

pub(super) async fn flush(scope: &Scope<'_>, request: &Request) -> Result<Flushed, E> {
    if request.dry_run {
        return Err(E::AdmPreconditionFailed);
    }
    let saves = scope.saves.as_ref().ok_or(E::AdmTargetUnavailable)?;
    let deadline = Instant::now() + SAVED_WITHIN;
    // The Channels save at once and share the one time.
    let mut pending: Vec<_> = saves
        .iter()
        .map(|channel| Box::pin(channel.save_all(deadline)))
        .collect();
    let mut saved = Vec::with_capacity(pending.len());
    std::future::poll_fn(|context| {
        pending.retain_mut(|save| match save.as_mut().poll(context) {
            std::task::Poll::Ready(result) => {
                saved.push(flushed(result));
                false
            }
            std::task::Poll::Pending => true,
        });
        if pending.is_empty() {
            std::task::Poll::Ready(())
        } else {
            std::task::Poll::Pending
        }
    })
    .await;
    together(saved)
}

/// What the saves of all Channels prove together: every one of them has to be complete.
fn together(saved: Vec<Result<Flushed, E>>) -> Result<Flushed, E> {
    saved
        .into_iter()
        .reduce(|all, one| {
            Ok(match (all?, one?) {
                (Flushed::UpTo(all), Flushed::UpTo(one)) => Flushed::UpTo(all.min(one)),
                _ => Flushed::WrittenAtOnce,
            })
        })
        .unwrap_or(Err(E::AdmTargetUnavailable))
}

fn flushed(saved: Option<SavedAll>) -> Result<Flushed, E> {
    match saved {
        Some(SavedAll::Saved { at }) => Ok(Flushed::UpTo(at)),
        Some(SavedAll::Off) => Ok(Flushed::WrittenAtOnce),
        Some(SavedAll::Unsaved(entries)) => {
            incomplete("late", entries);
            Err(E::AdmBusy)
        }
        // The play of somebody went back, so this was no save of all that was shown.
        Some(SavedAll::Refused(entries)) => {
            incomplete("refused", entries);
            Err(E::AdmPreconditionFailed)
        }
        Some(SavedAll::LostRight) | None => Err(E::AdmTargetUnavailable),
    }
}

fn incomplete(why: &str, entries: usize) {
    crate::node::serve::event(&format!(
        "event=channel_runtime state=world_save_incomplete reason={why} entries={entries}"
    ));
}

/// A host drain receipt that is told in the result and not recorded yet.
pub(super) struct Drained {
    operation: String,
    digest: String,
}

/// Whether the signed command holds the authority for this save now.
async fn authorize(
    tx: &mut PgConnection,
    request: &Request,
    request_json: &Value,
    attempt: Attempt,
) -> Result<(), Reply> {
    if attempt == Attempt::ConflictRecorded {
        return Err(refused(E::AdmIdempotencyConflict));
    }
    if attempt != Attempt::Registered
        || request.actor.permission != Operation::WorldSaveNow.permission()
    {
        return Err(refused(E::AdmForbidden));
    }
    if request.reason.is_none() {
        return Err(refused(E::AdmControlMissing));
    }
    // A save changes nothing that a preview could show.
    if request.dry_run {
        return Err(refused(E::AdmPreconditionFailed));
    }
    let target = serde_json::to_value(&request.target).map_err(|_| refused(E::AdmInternal))?;
    authorize_effect(tx, request_json, &[target])
        .await
        .map_err(auth_error)
}

pub(super) async fn execute(
    tx: &mut PgConnection,
    scope: &Scope<'_>,
    (request, request_json): (&Request, &Value),
    params: ReadParams,
    flushed: Result<Flushed, E>,
    attempt: Attempt,
) -> Result<(NodeResult, Option<Drained>), Reply> {
    authorize(tx, request, request_json, attempt).await?;
    if params.preview_digest.is_some() {
        return Err(refused(E::AdmPreconditionFailed));
    }
    if request.target.node_id.is_none() && messages::other_channels(tx, scope).await? {
        return Err(refused(E::AdmTargetUnavailable));
    }
    let age = match flushed.map_err(refused)? {
        Flushed::UpTo(at) => at.elapsed(),
        Flushed::WrittenAtOnce => {
            let playing: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM game_durability_reconnect_sessions
                 WHERE world_id = $1::text::uuid AND session_state <> 3)",
            )
            .bind(&scope.world)
            .fetch_one(&mut *tx)
            .await
            .map_err(read_error)?;
            if playing {
                return Err(refused(E::AdmTargetUnavailable));
            }
            Duration::ZERO
        }
    };
    let (save_receipt_id, saved_at): (String, String) = sqlx::query_as(
        r#"SELECT uuidv7()::text,
                  to_char((clock_timestamp() - make_interval(secs => $1)) AT TIME ZONE 'UTC',
                          'YYYY-MM-DD"T"HH24:MI:SS.US"Z"')"#,
    )
    .bind(age.as_secs_f64())
    .fetch_one(&mut *tx)
    .await
    .map_err(read_error)?;
    // The receipt is evidence about one node, so both commands have to name it.
    let planned: Option<(String, Option<String>, bool)> = if request.target.node_id.is_some() {
        sqlx::query_as(
            "SELECT receipt_digest, drain_operation, recorded
             FROM game_admin_plan_host_drain_receipt(
                 $1::text::uuid,$2::text::uuid,$3::text::uuid,$4::text::uuid)",
        )
        .bind(&scope.world)
        .bind(&scope.channel)
        .bind(&request.admin_operation_id)
        .bind(&save_receipt_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(read_error)?
    } else {
        None
    };
    let drain_receipt = planned.as_ref().map(|(digest, ..)| digest.clone());
    let drained = planned.and_then(|(digest, operation, recorded)| {
        operation
            .filter(|_| !recorded)
            .map(|operation| Drained { operation, digest })
    });
    Ok((
        NodeResult::WorldSaveNow(SaveReceipt {
            drain_receipt,
            save_receipt_id,
            saved_at,
        }),
        drained,
    ))
}

/// Record the host drain receipt that the stored result names. The attempt and the node receipt
/// of this command are written already, in this transaction. A different answer rolls all back.
pub(super) async fn issue(
    tx: &mut PgConnection,
    scope: &Scope<'_>,
    request: &Request,
    drained: &Drained,
) -> Result<(), Reply> {
    let issued: Option<String> = sqlx::query_scalar(
        "SELECT game_admin_issue_host_drain_receipt(
             $1::text::uuid,$2::text::uuid,$3::text::uuid,$4::text::uuid)",
    )
    .bind(&scope.world)
    .bind(&scope.channel)
    .bind(&drained.operation)
    .bind(&request.admin_operation_id)
    .fetch_one(tx)
    .await
    .map_err(write_error)?;
    if issued.as_ref() != Some(&drained.digest) {
        return Err(refused(E::AdmInternal));
    }
    Ok(())
}

/// The save of a test Channel whose journal is `saves`.
#[cfg(test)]
pub(crate) async fn dispatch_save_fixture(
    h: &crate::bestiary_postgres_harness::Harness,
    saves: &crate::gameplay_transport::gameplay_drain::ChannelSaves,
    envelope: oteryn_admin_contracts::NodeAdminRequest,
) -> crate::bestiary_postgres_harness::TestResult<Reply> {
    let assignment = crate::bestiary_postgres_harness::scope()?;
    let channel = assignment.channel_id().ok_or("test channel missing")?;
    let scope = Scope {
        raid: None,
        spawn: None,
        world: super::uuid_text(assignment.world_id().as_bytes()),
        channel: super::uuid_text(channel.as_bytes()),
        registration: h.node.fact(),
        generation: 1,
        staff_rename_recovery: None,
        value_changes: None,
        messages: None,
        saves: Some(vec![saves.clone()]),
    };
    h.root.await_ready().await?;
    Ok(super::execute(&h.root, &scope, envelope).await)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_save_of_two_channels_is_as_old_as_the_older_and_needs_both() {
        let older = Instant::now();
        let newer = older + Duration::from_secs(1);
        assert!(matches!(
            together(vec![Ok(Flushed::UpTo(newer)), Ok(Flushed::UpTo(older))]),
            Ok(Flushed::UpTo(at)) if at == older
        ));
        assert!(matches!(
            together(vec![Ok(Flushed::UpTo(older)), Ok(Flushed::WrittenAtOnce)]),
            Ok(Flushed::WrittenAtOnce)
        ));
        for saved in [
            vec![Ok(Flushed::UpTo(older)), Err(E::AdmBusy)],
            vec![Err(E::AdmBusy), Ok(Flushed::UpTo(older))],
        ] {
            assert!(matches!(together(saved), Err(E::AdmBusy)));
        }
        assert!(matches!(together(Vec::new()), Err(E::AdmTargetUnavailable)));
    }
}
