use super::fixture::{Harness, debug};
use super::{TestResult, item_craft_fixtures::exchange};
use crate::foundation::CommandId;
use crate::gameplay_transport::{
    ComposedFreshAdmission,
    connection::{AdmittedSession, ControlLossResult},
    item_craft::STALL_EVENT_CRAFT_COMMIT,
};
use oteryn_protocol_oteryn::world_object::{self as wire, UseDisposition};
use sqlx::AssertSqlSafe;
use std::{cell::Cell, num::NonZeroU32, time::Duration};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Fault {
    Combined,
    PrewriteRead,
}

pub(super) async fn prewrite_read_refusal(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    payload: &[u8],
    source: Option<NonZeroU32>,
    table: &'static str,
) -> TestResult {
    eprintln!("prewrite receipt fault fixture database created for {table}");
    sqlx::query(AssertSqlSafe(format!("ALTER TABLE {table} RENAME TO unreadable_prewrite_receipts")))
        .execute(&h.pool).await?;
    let ordinal = admitted.continuity.next_command_id;
    let result = exchange(owner, admitted, ordinal, payload, source).await;
    sqlx::query(AssertSqlSafe(format!("ALTER TABLE unreadable_prewrite_receipts RENAME TO {table}")))
        .execute(&h.pool).await?;
    let (next, disposition, _) = result?;
    assert_eq!(disposition, UseDisposition::Rejected);
    assert_eq!(next.continuity.next_command_id, ordinal + 1);
    assert!(owner.states.command_ingress.resumable(&next));
    assert_eq!(sqlx::query_scalar::<_, i64>(AssertSqlSafe(format!("SELECT count(*) FROM {table}")))
        .fetch_one(&h.pool).await?, 0);
    Ok(())
}

pub(super) async fn definitive_rollback(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    payload: &[u8],
    source: Option<NonZeroU32>,
    table: &'static str,
) -> TestResult<AdmittedSession> {
    install_definitive_rollback(h, table, "INSERT").await?;
    let ordinal = admitted.continuity.next_command_id;
    let (next, disposition, _) = exchange(owner, admitted, ordinal, payload, source).await?;
    assert_eq!(disposition, UseDisposition::Rejected);
    assert_eq!(next.continuity.next_command_id, ordinal + 1);
    let receipts: i64 = sqlx::query_scalar(AssertSqlSafe(format!("SELECT count(*) FROM {table}")))
        .fetch_one(&h.pool)
        .await?;
    assert_eq!(receipts, 0, "25P04 rolled back the write");
    sqlx::query(AssertSqlSafe(format!(
        "DROP TRIGGER reject_event_commit ON {table}"
    )))
    .execute(&h.pool)
    .await?;
    super::maintain_ready(owner.root).await?;
    Ok(next)
}

pub(super) async fn install_definitive_rollback(
    h: &Harness,
    table: &'static str,
    event: &'static str,
) -> TestResult {
    sqlx::query("CREATE FUNCTION reject_event_commit() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN RAISE EXCEPTION 'event transaction rolled back' USING ERRCODE='25P04'; END $$")
        .execute(&h.pool).await?;
    sqlx::query(AssertSqlSafe(format!(
        "CREATE CONSTRAINT TRIGGER reject_event_commit AFTER {event} ON {table} DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION reject_event_commit()"
    ))).execute(&h.pool).await?;
    Ok(())
}

pub(super) async fn ack_and_resume(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    exchange: impl Future<Output = TestResult<AdmittedSession>>,
    table: &'static str,
) -> TestResult {
    let (lost, reached) = STALL_EVENT_CRAFT_COMMIT
        .scope(Cell::new(false), async {
            let lost = exchange.await?;
            Ok::<_, Box<dyn std::error::Error>>((lost, STALL_EVENT_CRAFT_COMMIT.with(Cell::get)))
        })
        .await?;
    assert!(
        reached,
        "PostgreSQL committed before withholding the response"
    );
    super::maintain_ready(owner.root).await?;
    assert_eq!(
        owner
            .lose_control_for_cause(lost, Duration::ZERO, None)
            .await,
        ControlLossResult::Recorded
    );
    let ingress = &owner.states.command_ingress;
    let (original, payload, _) = ingress
        .pending_use_receipt(lost.game_session_id, lost.item_fence)
        .flatten()
        .ok_or("event USE binding")?;
    assert_eq!(original.command_id(), CommandId::new(2).map_err(debug)?);
    sqlx::query(AssertSqlSafe(format!(
        "ALTER TABLE {table} RENAME TO unreadable_event_receipts"
    )))
    .execute(&h.pool)
    .await?;
    let failed = owner.recover_pending_use_receipt(&lost).await;
    sqlx::query(AssertSqlSafe(format!(
        "ALTER TABLE unreadable_event_receipts RENAME TO {table}"
    )))
    .execute(&h.pool)
    .await?;
    assert_eq!(failed, None);
    assert!(ingress.pending_reconciliation(original));
    let (_, reply) = super::item_mutation_receipt::resume_replay_command(
        owner,
        lost,
        original,
        wire::COMMAND_TYPE_USE_INTENT,
        &payload,
        lost.continuity.server_sequence,
    )
    .await?;
    assert_eq!(
        wire::decode_use_result(&reply).map_err(debug)?,
        UseDisposition::Committed
    );
    assert!(!ingress.pending_reconciliation(original));
    Ok(())
}
