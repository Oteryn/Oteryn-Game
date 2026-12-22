use super::*;

#[derive(Clone, Copy)]
pub(super) enum Fault {
    Backpack,
    Board,
    ResetDay,
    Receipt,
    PreparationCommit,
    RevisionReadCommit,
}

impl Fault {
    pub(super) fn tag(self) -> &'static str {
        match self {
            Self::Backpack => "task_board_read_backpack",
            Self::Board => "task_board_read_board",
            Self::ResetDay => "task_board_read_reset_day",
            Self::Receipt => "task_board_read_receipt",
            Self::PreparationCommit => "task_board_preparation_commit_loss",
            Self::RevisionReadCommit => "task_board_revision_read_commit_loss",
        }
    }
}

fn run_fault(fault: Fault) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        eprintln!("<TASK_BOARD> POSTGRES_CASE_SKIPPED: {}", fault.tag());
        return Ok(());
    }
    super::super::kill_reward_e2e_fixtures::scenario_thread::run(fault.tag(), move || {
        scenario_with_bootstrap(
            None,
            false,
            BootstrapCase::Standard,
            Some(BoardUpdateCase::ReadFailure(fault)),
            false,
            None,
        )
    })
}

#[test]
fn task_board_retired_talisman_purchase_refuses_with_backpack_unavailable() -> TestResult {
    run_fault(Fault::Backpack)
}

#[test]
fn task_board_sql_read_failure_refuses_full_refresh_and_keeps_session() -> TestResult {
    run_fault(Fault::Board)
}

#[test]
fn task_board_sql_read_failure_refuses_claim_on_reset_day_read_and_keeps_session() -> TestResult {
    run_fault(Fault::ResetDay)
}

#[test]
fn task_board_sql_read_failure_refuses_claim_on_receipt_read_and_keeps_session() -> TestResult {
    run_fault(Fault::Receipt)
}

#[test]
fn task_board_shop_preparation_commit_loss_is_a_sequenced_read_refusal() -> TestResult {
    run_fault(Fault::PreparationCommit)
}

#[test]
fn task_board_talisman_revision_read_commit_loss_is_a_sequenced_read_refusal() -> TestResult {
    run_fault(Fault::RevisionReadCommit)
}

async fn read_commit_loss(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    harness: &Harness,
    admitted: &mut AdmittedSession,
    revision_read: bool,
) -> TestResult {
    use crate::gameplay_transport::task_board::TASK_BOARD_REVISION_READ_COMMIT_LOSS;
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };

    let command = admitted.continuity.next_command_id;
    let kind = wire::COMMAND_TYPE_TASK_BOARD;
    let receipts = || sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_task_board_receipts");
    let before = receipts().fetch_one(&harness.pool).await?;
    let armed = Arc::new(AtomicBool::new(true));
    let requests = [if revision_read {
        full_request(18, 0, "")
    } else {
        // The Vexclaw Doll offer reaches item mint preparation.
        full_request(16, 21, "")
    }];
    let attempt = serve_attempt_kind(owner, admitted, command, &requests, kind);
    let attempt = if revision_read {
        TASK_BOARD_REVISION_READ_COMMIT_LOSS
            .scope(armed.clone(), attempt)
            .await
    } else {
        crate::durability::DurabilityRoot::with_task_board_preparation_commit_loss(
            armed.clone(),
            attempt,
        )
        .await
    };
    assert!(
        !armed.load(Ordering::Relaxed),
        "the selected read reached COMMIT"
    );
    let (_, replies) = attempt?;
    assert_eq!(replies, [(command, CommandStatus::Rejected, Vec::new())]);
    assert!(owner.states.command_ingress.resumable(admitted));
    assert_eq!(receipts().fetch_one(&harness.pool).await?, before);
    super::super::maintain_ready(owner.root).await?;
    let (_, replies) = serve_attempt_kind(
        owner,
        admitted,
        command + 1,
        &[full_request(4, 0, "")],
        kind,
    )
    .await?;
    assert_eq!(replies.len(), 1);
    assert_eq!(replies[0].1, CommandStatus::Accepted);
    Ok(())
}

pub(super) async fn check(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    harness: &Harness,
    admitted: &mut AdmittedSession,
    fault: Fault,
) -> TestResult {
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        BUNDLE_WORLD_OFFERED_CAPABILITIES,
        &[
            1,
            wire::CAPABILITY_TASK_BOARD_V1,
            wire::full::CAPABILITY_TASK_BOARD_DAILY_BOUNTY_V1,
            wire::full::CAPABILITY_TASK_BOARD_DAILY_BOUNTY_CLAIMED_V1,
        ],
    )
    .ok_or("Task Board capability selection")?;
    for capability in [
        wire::full::CAPABILITY_TASK_BOARD_DAILY_BOUNTY_V1,
        wire::full::CAPABILITY_TASK_BOARD_DAILY_BOUNTY_CLAIMED_V1,
    ] {
        assert!(
            admitted
                .continuity
                .selected_capabilities
                .contains(capability)
        );
    }

    let (kind, action, break_read, restore_read) = match fault {
        Fault::Backpack => return retired_purchase_without_backpack(owner, harness, admitted).await,
        Fault::PreparationCommit => return read_commit_loss(owner, harness, admitted, false).await,
        Fault::RevisionReadCommit => return read_commit_loss(owner, harness, admitted, true).await,
        Fault::Board => (
            wire::COMMAND_TYPE_TASK_BOARD,
            4,
            "ALTER TABLE game_character_task_boards RENAME COLUMN body TO unavailable_body",
            "ALTER TABLE game_character_task_boards RENAME COLUMN unavailable_body TO body",
        ),
        Fault::ResetDay => (
            wire::full::COMMAND_CLAIM_DAILY_BOUNTY_TOKEN,
            wire::full::ACTION_CLAIM_DAILY_BOUNTY_TOKEN,
            "ALTER FUNCTION game_task_board_reset_day(uuid) RENAME TO unavailable_reset_day",
            "ALTER FUNCTION unavailable_reset_day(uuid) RENAME TO game_task_board_reset_day",
        ),
        Fault::Receipt => (
            wire::full::COMMAND_CLAIM_DAILY_BOUNTY_TOKEN,
            wire::full::ACTION_CLAIM_DAILY_BOUNTY_TOKEN,
            "ALTER TABLE game_task_board_receipts RENAME COLUMN reply TO unavailable_reply",
            "ALTER TABLE game_task_board_receipts RENAME COLUMN unavailable_reply TO reply",
        ),
    };
    let receipts = sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_task_board_receipts");
    let before = receipts.fetch_one(&harness.pool).await?;
    let payload = full_request(action, 0, "");
    let first = admitted.continuity.next_command_id;
    let session = (
        admitted.game_session_id,
        admitted.continuity.connection_generation,
    );
    sqlx::query(break_read).execute(&harness.pool).await?;
    let attempt = serve_attempt_kind(
        owner,
        admitted,
        first,
        &[payload.clone(), payload.clone()],
        kind,
    )
    .await;
    sqlx::query(restore_read).execute(&harness.pool).await?;

    let (end, replies) = attempt?;
    assert!(matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)));
    let expected = [
        (first, CommandStatus::Rejected, Vec::new()),
        (first + 1, CommandStatus::Rejected, Vec::new()),
    ];
    if replies != expected {
        return Err(format!(
            "{} expected two sequenced rejections, got {replies:?} ({end:?})",
            fault.tag()
        )
        .into());
    }
    assert_eq!(admitted.continuity.next_command_id, first + 2);
    assert_eq!(
        (
            admitted.game_session_id,
            admitted.continuity.connection_generation,
        ),
        session
    );
    assert!(owner.states.command_ingress.resumable(admitted));
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_task_board_receipts")
            .fetch_one(&harness.pool)
            .await?,
        before
    );

    let follow_up = payload;
    let (end, replies) =
        serve_attempt_kind(owner, admitted, first + 2, &[follow_up], kind).await?;
    assert!(matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)));
    assert_eq!(
        (
            admitted.game_session_id,
            admitted.continuity.connection_generation,
        ),
        session
    );
    assert_eq!(replies.len(), 1);
    assert_eq!(replies[0].1, CommandStatus::Accepted);
    let (reply, _) =
        wire::full::decode_reply_with_extensions(&replies[0].2, false, true).map_err(debug)?;
    assert_eq!(reply.refusal, 0);
    assert_eq!(
        reply.bounty.daily_bounty_claimed_for_committed_reset,
        kind == wire::full::COMMAND_CLAIM_DAILY_BOUNTY_TOKEN
    );
    println!(
        "<TASK_BOARD> POSTGRES_CASE_COMPLETED: {} sequenced_rejections=2 resumed=true",
        fault.tag()
    );
    Ok(())
}

async fn retired_purchase_without_backpack(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    harness: &Harness,
    admitted: &mut AdmittedSession,
) -> TestResult {
    sqlx::query("ALTER TABLE game_item_container_slots RENAME TO unavailable_backpack_slots")
        .execute(&harness.pool)
        .await?;
    let command = admitted.continuity.next_command_id;
    let attempt = serve_attempt(
        owner,
        admitted,
        command,
        &[full_request(17, 0, "")],
    )
    .await;
    sqlx::query("ALTER TABLE unavailable_backpack_slots RENAME TO game_item_container_slots")
        .execute(&harness.pool)
        .await?;
    let (_, replies) = attempt?;
    let [(id, status, payload)] = replies.as_slice() else {
        return Err("expected one retired purchase reply".into());
    };
    assert_eq!((*id, *status), (command, CommandStatus::Accepted));
    let (reply, _) = wire::full::decode_reply_with_extensions(payload, false, true).map_err(debug)?;
    assert_eq!(reply.refusal, 12);
    assert!(owner.states.command_ingress.resumable(admitted));
    // This session negotiated the claimed flag, so its follow-up reply carries it too.
    let query = admitted.continuity.next_command_id;
    let replies = serve_from(owner, admitted, query, &[full_request(4, 0, "")]).await?;
    assert_eq!(replies[0].1, CommandStatus::Accepted, "{replies:?}");
    let (reply, _) =
        wire::full::decode_reply_with_extensions(&replies[0].2, false, true).map_err(debug)?;
    assert_eq!(reply.refusal, 0);
    Ok(())
}
