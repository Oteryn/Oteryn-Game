use super::fixture::{Harness, debug, run};
use super::{TestResult, maintain_ready, prepare_current_session};
use crate::durability::platform_streams::enforcement_wire::{
    Code, Command, EnforcementResult, Intent, RuntimeEffect, State, StreamState,
};

#[test]
fn platform_mute_future_replacement_retains_effect_and_waits_for_runtime() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            run(async |admin| {
                let h =
                    Harness::create_with_admission_seed(admin, "platform_mute_timing", true, false)
                        .await?;
                let result = timed_replacement(&h).await;
                h.cleanup().await?;
                result
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "MUTE timing test thread failed")?
        .map_err(Into::into)
}

#[test]
fn platform_mute_revoke_lifts_current_and_scheduled_windows_online_and_offline() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            run(async |admin| {
                let h =
                    Harness::create_with_admission_seed(admin, "platform_mute_revoke", true, false)
                        .await?;
                let result = revoke_windows(&h).await;
                h.cleanup().await?;
                result
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "MUTE revocation test thread failed")?
        .map_err(Into::into)
}

async fn timed_replacement(h: &Harness) -> TestResult {
    let session = prepare_current_session(h)
        .await?
        .binding()
        .candidate_session;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut cmd = enable(h).await?;
    let start = cmd.effective_at_ms.ok_or("start")?;
    assert_eq!(decide(h, &authority, &cmd).await?.state, State::Applied);

    cmd.operation_id = uuid(702);
    cmd.intent = Intent::Replace;
    cmd.decision_revision = 3;
    cmd.prior_decision_revision = Some(1);
    let switch_at = start + 60_000;
    let new_end = start + 120_000;
    cmd.effective_at_ms = Some(switch_at);
    cmd.expires_at_ms = Some(new_end);
    let raw = cmd.encode().ok_or("encode replacement")?;
    let first = decide_raw(h, &authority, &raw).await?;
    let pending = EnforcementResult::parse(&first).ok_or("pending result")?;
    assert_eq!(
        (
            pending.state,
            pending.result_code,
            pending.runtime_effect,
            pending.accepted_decision_revision
        ),
        (
            State::AcceptedPending,
            Code::PendingRuntime,
            RuntimeEffect::None,
            cmd.decision_revision
        ),
    );
    assert_eq!(decide_raw(h, &authority, &raw).await?, first);
    assert_eq!(wait(h, &authority, session).await?, Some(60));

    let mut stale_revoke = cmd.clone();
    stale_revoke.intent = Intent::Revoke;
    stale_revoke.operation_id = uuid(703);
    stale_revoke.decision_revision = 2;
    stale_revoke.effective_at_ms = None;
    stale_revoke.expires_at_ms = None;
    assert_eq!(
        decide(h, &authority, &stale_revoke).await?.result_code,
        Code::StaleRevision
    );
    clock(h, switch_at).await?;
    assert_eq!(wait(h, &authority, session).await?, Some(60));
    let terminal = decide_raw(h, &authority, &raw).await?;
    let terminal_receipt = EnforcementResult::parse(&terminal).ok_or("terminal result")?;
    assert_eq!(
        (
            terminal_receipt.state,
            terminal_receipt.runtime_effect,
            terminal_receipt.receipt_revision
        ),
        (State::Replaced, RuntimeEffect::OnlineApplied, 2),
    );
    assert_eq!(decide_raw(h, &authority, &raw).await?, terminal);
    clock(h, new_end).await?;
    assert_eq!(wait(h, &authority, session).await?, None);

    cmd.operation_id = uuid(704);
    cmd.intent = Intent::Apply;
    cmd.sanction_stream_id = uuid(705);
    cmd.decision_revision = 1;
    cmd.prior_decision_revision = None;
    let expired = decide(h, &authority, &cmd).await?;
    assert_eq!(
        (expired.state, expired.stream_state, expired.runtime_effect),
        (State::Applied, StreamState::Expired, RuntimeEffect::None)
    );
    Ok(())
}

async fn revoke_windows(h: &Harness) -> TestResult {
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut cmd = enable(h).await?;
    let start = cmd.effective_at_ms.ok_or("start")?;
    assert_eq!(
        decide(h, &authority, &cmd).await?.runtime_effect,
        RuntimeEffect::OnNextAdmission
    );
    let offline_revoke = revoke(&cmd, uuid(710), 2);
    let receipt = decide(h, &authority, &offline_revoke).await?;
    assert_eq!(
        (receipt.state, receipt.runtime_effect),
        (State::Revoked, RuntimeEffect::None)
    );

    let session = prepare_current_session(h)
        .await?
        .binding()
        .candidate_session;
    assert_eq!(wait(h, &authority, session).await?, None);
    cmd.operation_id = uuid(711);
    cmd.sanction_stream_id = uuid(712);
    assert_eq!(
        decide(h, &authority, &cmd).await?.runtime_effect,
        RuntimeEffect::OnlineApplied
    );
    cmd.operation_id = uuid(713);
    cmd.intent = Intent::Replace;
    cmd.prior_decision_revision = Some(cmd.decision_revision);
    cmd.decision_revision = 2;
    let switch_at = start + 60_000;
    cmd.effective_at_ms = Some(switch_at);
    assert_eq!(
        decide(h, &authority, &cmd).await?.state,
        State::AcceptedPending
    );
    assert!(wait(h, &authority, session).await?.is_some());
    let online_revoke = revoke(&cmd, uuid(714), 3);
    let raw = online_revoke.encode().ok_or("encode revoke")?;
    let terminal = decide_raw(h, &authority, &raw).await?;
    let receipt = EnforcementResult::parse(&terminal).ok_or("revoke receipt")?;
    assert_eq!(
        (receipt.state, receipt.runtime_effect),
        (State::Revoked, RuntimeEffect::OnlineApplied)
    );
    assert_eq!(wait(h, &authority, session).await?, None);
    assert_eq!(decide_raw(h, &authority, &raw).await?, terminal);

    clock(h, switch_at).await?;
    let pending_replay = decide(h, &authority, &cmd).await?;
    assert_eq!(
        (
            pending_replay.state,
            pending_replay.result_code,
            pending_replay.receipt_revision
        ),
        (State::Rejected, Code::StaleRevision, 2)
    );
    assert_eq!(wait(h, &authority, session).await?, None);
    Ok(())
}

async fn enable(h: &Harness) -> TestResult<Command> {
    let mut cmd = Command::parse(include_bytes!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../docs/contracts/fixtures/game-enforcement-wire-v1/command-apply.json"
    )))
    .ok_or("MUTE command fixture")?;
    (cmd.account_id, cmd.character_id) = sqlx::query_as(
        "SELECT account_id::text, character_id::text FROM game_character_roots LIMIT 1",
    )
    .fetch_one(&h.pool)
    .await?;
    clock(h, cmd.effective_at_ms.ok_or("start")?).await?;
    sqlx::query(
        "UPDATE game_platform_enforcement_configuration
                 SET enabled=true,supported_policy_revision=1 WHERE singleton",
    )
    .execute(&h.pool)
    .await?;
    Ok(cmd)
}

async fn wait(
    h: &Harness,
    authority: &super::ReconciledCharacterAuthority<'_, '_>,
    session: crate::foundation::GameSessionId,
) -> TestResult<Option<u32>> {
    maintain_ready(&h.root).await?;
    h.root
        .platform_mute_for_session(authority, session)
        .await
        .map_err(debug)
}

fn revoke(command: &Command, operation_id: String, decision_revision: i64) -> Command {
    Command {
        operation_id,
        intent: Intent::Revoke,
        decision_revision,
        prior_decision_revision: Some(command.decision_revision),
        effective_at_ms: None,
        expires_at_ms: None,
        ..command.clone()
    }
}

fn uuid(n: u16) -> String {
    format!("019a0000-0000-7000-8000-{n:012}")
}

async fn clock(h: &Harness, now: i64) -> TestResult {
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "CREATE OR REPLACE FUNCTION game_platform_enforcement_now_ms()
         RETURNS BIGINT LANGUAGE sql SET search_path=pg_catalog,public
         AS $$ SELECT {now}::bigint $$"
    )))
    .execute(&h.pool)
    .await?;
    Ok(())
}

async fn decide(
    h: &Harness,
    authority: &super::ReconciledCharacterAuthority<'_, '_>,
    command: &Command,
) -> TestResult<EnforcementResult> {
    let result = decide_raw(h, authority, &command.encode().ok_or("encode command")?).await?;
    EnforcementResult::parse(&result).ok_or_else(|| "parse result".into())
}

async fn decide_raw(
    h: &Harness,
    authority: &super::ReconciledCharacterAuthority<'_, '_>,
    command: &[u8],
) -> TestResult<Vec<u8>> {
    maintain_ready(&h.root).await?;
    let raw = h
        .root
        .decide_platform_enforcement(authority, &h.node, command)
        .await
        .map_err(debug)?;
    let result = EnforcementResult::parse(&raw).ok_or("parse receipt")?;
    let outbox: Vec<u8> = sqlx::query_scalar(
        "SELECT result_bytes FROM game_platform_enforcement_result_outbox
         WHERE operation_id = $1::uuid AND receipt_revision = $2",
    )
    .bind(&result.operation_id)
    .bind(i32::from(result.receipt_revision))
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(outbox, raw);
    Ok(raw)
}
