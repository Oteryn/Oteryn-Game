//! Command 181 preserves pending DustLimit-only reservations and their budgets.
use super::super::fixture::debug;
use super::*;
use crate::durability::character_forge_dust::{
    ForgeDustLimitCandidate, ForgeDustLimitError, ForgeDustLimitRequest,
};
use crate::foundation::{CommandId, CommandRef};

pub(super) async fn refuse_new_login(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    deps: &super::super::Dependencies,
    admitted: &mut AdmittedSession,
) -> TestResult {
    let before = balances(h).await?;
    let action = request(Operation::DustLimit, 201);
    let frozen = freeze(owner, *admitted, action).await?;
    stop_receipts(h).await?;
    fail_legacy(owner, *admitted, &frozen).await?;
    resume_receipts(h).await?;
    assert_eq!(legacy_work(h, action).await?, 1);
    assert_eq!(written_rows(h).await?, (0, 0, 0, 0, 0, 0));
    assert_eq!(balances(h).await?, before);

    let original_login = admitted.game_session_id;
    super::recovery::fresh_login(h, owner, deps, admitted).await?;
    assert_ne!(admitted.game_session_id, original_login);
    let (status, reply) = exchange(owner, admitted, action).await?;
    let work_units = legacy_work(h, action).await?;
    let rows = written_rows(h).await?;
    let balance = balances(h).await?;
    if (status, reply, work_units, rows, balance)
        != (CommandStatus::Rejected, Value::Null, 1, (0, 0, 0, 0, 0, 0), before)
    {
        return Err(format!(
            "legacy DustLimit login status={status:?} work_units={work_units} rows={rows:?} balance={balance:?}, expected Rejected, one work unit, no rows and balance={before:?}"
        )
        .into());
    }
    eprintln!(
        "FORGE POSTGRES_CASE_COMPLETED legacy_dust_limit status={status:?} work_units={work_units} rows={rows:?} balance={balance:?}"
    );
    Ok(())
}

// Common reservation, prepared command, operation, legacy receipt, audit and cooldown.
async fn written_rows(h: &Harness) -> TestResult<(i64, i64, i64, i64, i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT (SELECT count(*) FROM game_forge_reservations),
                (SELECT count(*) FROM game_forge_prepared_commands),
                (SELECT count(*) FROM game_forge_operations),
                (SELECT count(*) FROM game_forge_dust_limit_receipts),
                (SELECT count(*) FROM game_item_audit_outbox),
                (SELECT count(*) FROM game_forge_cooldowns)",
    )
    .fetch_one(&h.pool)
    .await?)
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    deps: &super::super::Dependencies,
    admitted: &mut AdmittedSession,
) -> TestResult {
    let before = balances(h).await?;
    let first = request(Operation::DustLimit, 201);
    let frozen = freeze(owner, *admitted, first).await?;
    stop_receipts(h).await?;
    for _ in 0..3 {
        fail_legacy(owner, *admitted, &frozen).await?;
    }
    resume_receipts(h).await?;
    assert_eq!(legacy_work(h, first).await?, 3);
    assert_eq!(
        exchange(owner, admitted, first).await?,
        (CommandStatus::Rejected, Value::Null)
    );
    assert_eq!(
        written_rows(h).await?, (0, 0, 0, 0, 0, 0),
        "an exhausted legacy reservation cannot receive a fresh allowance"
    );
    assert_eq!(legacy_work(h, first).await?, 3);
    assert_eq!(balances(h).await?, before);

    let second = request(Operation::DustLimit, 202);
    let frozen = freeze(owner, *admitted, second).await?;
    stop_receipts(h).await?;
    fail_legacy(owner, *admitted, &frozen).await?;
    resume_receipts(h).await?;
    assert_eq!(legacy_work(h, second).await?, 1);
    assert_eq!(
        exchange(owner, admitted, second).await?,
        (CommandStatus::Rejected, Value::Null)
    );
    assert_eq!(legacy_work(h, second).await?, 1);
    assert_eq!(written_rows(h).await?, (0, 0, 0, 0, 0, 0));
    stop_receipts(h).await?;
    for _ in 0..2 {
        fail_legacy(owner, *admitted, &frozen).await?;
    }
    assert_eq!(legacy_work(h, second).await?, 3);
    resume_receipts(h).await?;
    // A genuine fresh login keeps the Character's exhausted native occurrence unchanged.
    super::recovery::fresh_login(h, owner, deps, admitted).await?;
    assert_eq!(
        exchange(owner, admitted, second).await?,
        (CommandStatus::Rejected, Value::Null)
    );
    assert_eq!(legacy_work(h, second).await?, 3);
    let error = owner
        .root
        .commit_forge_dust_limit(
            owner.character,
            owner.holder,
            admitted.item_fence.ok_or("item fence")?,
            command(*admitted)?,
            &frozen,
        )
        .await
        .err()
        .ok_or("exhausted legacy API must refuse")?;
    assert!(
        matches!(error, ForgeDustLimitError::CapacityExceeded),
        "{error:?}"
    );
    assert_eq!(balances(h).await?, before);
    let history: i64 = sqlx::query_scalar("SELECT count(*) FROM game_forge_history")
        .fetch_one(&h.pool)
        .await?;
    assert_eq!(history, 0, "failed retries leave no history");
    assert_eq!(written_rows(h).await?, (0, 0, 0, 0, 0, 0));
    Ok(())
}

fn command(admitted: AdmittedSession) -> TestResult<CommandRef> {
    Ok(CommandRef::new(
        admitted.game_session_id,
        CommandId::new(admitted.continuity.next_command_id).map_err(debug)?,
    ))
}

async fn freeze(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    action: Request,
) -> TestResult<ForgeDustLimitCandidate> {
    owner
        .root
        .freeze_forge_dust_limit(
            owner.character,
            owner.holder,
            admitted.item_fence.ok_or("item fence")?,
            command(admitted)?,
            ForgeDustLimitRequest {
                occurrence_id: action.occurrence,
                expected_upgrade_count: 0,
            },
        )
        .await
        .map_err(debug)
}

async fn fail_legacy(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    frozen: &ForgeDustLimitCandidate,
) -> TestResult {
    let error = owner
        .root
        .commit_forge_dust_limit(
            owner.character,
            owner.holder,
            admitted.item_fence.ok_or("item fence")?,
            command(admitted)?,
            frozen,
        )
        .await
        .err()
        .ok_or("injected native receipt constraint must fail")?;
    assert!(
        matches!(error, ForgeDustLimitError::Unavailable(_)),
        "{error:?}"
    );
    Ok(())
}

async fn stop_receipts(h: &Harness) -> TestResult {
    sqlx::query("ALTER TABLE game_forge_dust_limit_receipts ADD CONSTRAINT forge_test_stop_legacy_effects CHECK(false) NOT VALID").execute(&h.pool).await?;
    Ok(())
}

async fn resume_receipts(h: &Harness) -> TestResult {
    sqlx::query(
        "ALTER TABLE game_forge_dust_limit_receipts DROP CONSTRAINT forge_test_stop_legacy_effects",
    )
    .execute(&h.pool)
    .await?;
    Ok(())
}

async fn legacy_work(h: &Harness, action: Request) -> TestResult<i16> {
    Ok(sqlx::query_scalar("SELECT work_units_used FROM game_forge_dust_limit_reservations WHERE occurrence_id=encode($1,'hex')::uuid").bind(action.occurrence.as_slice()).fetch_one(&h.pool).await?)
}
