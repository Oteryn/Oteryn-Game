//! Platform MUTE effects are read by the existing live player-chat gate.
use super::*;
use crate::durability::db::commit_semantic_read;
use crate::foundation::GameSessionId;

pub(super) async fn decide(
    tx: &mut Tx<'_>,
    command: &Command,
    current: Option<&Stream>,
    result: &mut EnforcementResult,
) -> Result<(), DurabilityError> {
    let now = result.decided_at_ms;
    let previous_window = match current {
        Some(stream) => active_window(tx, stream, &command.sanction_stream_id, now).await?,
        None => None,
    };
    apply(tx, &command.as_decision(), current, result).await?;

    let future = matches!(command.intent, Intent::Apply | Intent::Replace)
        && result.stream_state == StreamState::Pending;
    if future {
        result.state = State::AcceptedPending;
        result.result_code = Code::PendingRuntime;
    }

    // The stream row already fences older commands. Keep only the previously
    // effective window while the newer revision is waiting to become effective.
    if let (true, Some((start, end))) = (future, previous_window) {
        sqlx::query(
            "INSERT INTO game_platform_enforcement_retained_mutes
                (sanction_stream_id, decision_revision, effective_at_ms, expires_at_ms)
             VALUES ($1::uuid, $2, $3, $4)
             ON CONFLICT (sanction_stream_id) DO UPDATE
                 SET decision_revision = EXCLUDED.decision_revision,
                     effective_at_ms = EXCLUDED.effective_at_ms,
                     expires_at_ms = EXCLUDED.expires_at_ms",
        )
        .bind(&command.sanction_stream_id)
        .bind(command.decision_revision)
        .bind(start)
        .bind(end)
        .execute(&mut **tx)
        .await?;
    } else if current.is_some_and(|stream| stream.state == StreamState::Pending)
        && result.result_code != Code::PendingExpiry
    {
        sqlx::query(
            "DELETE FROM game_platform_enforcement_retained_mutes WHERE sanction_stream_id = $1::uuid",
        )
        .bind(&command.sanction_stream_id)
        .execute(&mut **tx)
        .await?;
    }

    let active = matches!(command.intent, Intent::Apply | Intent::Replace)
        && result.stream_state == StreamState::Active;
    let lifted = previous_window.is_some()
        && matches!(
            (command.intent, result.stream_state),
            (Intent::Revoke, _) | (Intent::Replace, StreamState::Expired)
        );
    if active || lifted {
        // The caller holds the admission relation and portfolio locks through
        // the outbox commit. No replacement generation can change this answer
        // before the character-scoped gate starts reading the new decision.
        let live: bool = sqlx::query_scalar(
            "SELECT EXISTS (
                 SELECT FROM game_durability_reconnect_sessions s
                 JOIN game_character_roots r USING (character_id)
                 WHERE s.character_id = $1::uuid AND s.account_id = $2::uuid
                   AND s.world_id = r.world_id AND s.session_state = 2
                   AND s.current_transport_ref IS NOT NULL AND NOT s.security_revoked
             )",
        )
        .bind(&command.character_id)
        .bind(&command.account_id)
        .fetch_one(&mut **tx)
        .await?;
        result.runtime_effect = match (live, active) {
            (true, _) => RuntimeEffect::OnlineApplied,
            (false, true) => RuntimeEffect::OnNextAdmission,
            (false, false) => RuntimeEffect::None,
        };
    }
    Ok(())
}

async fn active_window(
    tx: &mut Tx<'_>,
    stream: &Stream,
    id: &str,
    now: i64,
) -> Result<Option<(i64, i64)>, DurabilityError> {
    match stream.view(now) {
        StreamState::Active => Ok(stream.end.map(|end| (stream.start, end))),
        StreamState::Pending => Ok(sqlx::query_as(
            "SELECT effective_at_ms, expires_at_ms
             FROM game_platform_enforcement_retained_mutes
             WHERE sanction_stream_id = $1::uuid AND decision_revision = $2
               AND effective_at_ms <= $3 AND expires_at_ms > $3",
        )
        .bind(id)
        .bind(stream.revision)
        .bind(now)
        .fetch_optional(&mut **tx)
        .await?),
        _ => Ok(None),
    }
}

pub(super) async fn for_session(
    root: &DurabilityRoot,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    session: GameSessionId,
) -> Result<Option<u32>, DurabilityError> {
    let recovery = authority
        .record_for(root)
        .map_err(|_| DurabilityError::Unavailable)?;
    root.issue_semantic_pass_in_turn()
        .await?
        .run(move |holder, deadline| {
            Box::pin(async move {
                let mut tx = begin_semantic_transaction(holder, deadline).await?;
                assert_recovery_fence(&mut tx, &recovery).await?;
                let now: i64 = sqlx::query_scalar("SELECT game_platform_enforcement_now_ms()")
                    .fetch_one(&mut *tx)
                    .await?;
                if now <= 0 {
                    return Err(DurabilityError::Unavailable);
                }
                let remaining = remaining_ms(&mut tx, session, now).await?;
                commit_semantic_read(tx, deadline).await?;
                Ok(remaining.map(|ms| {
                    u32::try_from(ms / 1000 + i64::from(ms % 1000 != 0)).unwrap_or(u32::MAX)
                }))
            })
        })
        .await
}

async fn remaining_ms(
    tx: &mut Tx<'_>,
    session: GameSessionId,
    now: i64,
) -> Result<Option<i64>, DurabilityError> {
    Ok(sqlx::query_scalar(
        "SELECT effect.end_ms - $2
         FROM game_durability_reconnect_sessions s
         JOIN game_character_roots r
             ON r.character_id = s.character_id AND r.account_id = s.account_id
                AND r.world_id = s.world_id AND r.lifecycle = 1
         JOIN game_platform_enforcement_streams e
             ON e.character_id = r.character_id AND e.account_id = r.account_id
         LEFT JOIN game_platform_enforcement_retained_mutes prior
             ON prior.sanction_stream_id = e.sanction_stream_id
                AND prior.decision_revision = e.decision_revision
         CROSS JOIN LATERAL (
             SELECT CASE
                 WHEN e.effective_at_ms <= $2 THEN e.expires_at_ms
                 WHEN prior.effective_at_ms <= $2 THEN LEAST(prior.expires_at_ms, e.effective_at_ms)
             END AS end_ms
         ) effect
         WHERE s.game_session_id = encode($1, 'hex')::uuid AND s.session_state IN (1, 2)
           AND e.profile = 'MUTE' AND e.state IN ('PENDING', 'ACTIVE') AND effect.end_ms > $2
         ORDER BY effect.end_ms DESC LIMIT 1",
    )
    .bind(session.as_bytes().as_slice())
    .bind(now)
    .fetch_optional(&mut **tx)
    .await?)
}
