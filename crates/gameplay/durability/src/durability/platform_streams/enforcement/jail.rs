//! Authoritative jail windows and channel-owner receipts.
use super::*;
use crate::durability::character_last_position::{
    FinalLastPosition, LastPositionCell, LastPositionKey, LastPositionWrite, upsert_last_position,
};
use crate::durability::character_progression::assert_session_fence;
use crate::durability::db::{commit_semantic_read, lock_admission_relations};
use crate::durability::item_transfer::CurrentCharacterItemFence;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JailPlacement {
    Confine(LastPositionCell),
    Release(LastPositionCell),
}

#[derive(Debug, Clone, Copy)]
pub enum JailPlacementResult {
    Present,
    Relocated(FinalLastPosition),
    Deferred,
}

pub(super) async fn configured(tx: &mut Tx<'_>, character: &str) -> Result<bool, DurabilityError> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (SELECT FROM game_platform_enforcement_jail_worlds w
         JOIN game_character_roots r USING (world_id) WHERE r.character_id = $1::uuid)",
    )
    .bind(character)
    .fetch_one(&mut **tx)
    .await?)
}

pub(super) async fn decide(
    tx: &mut Tx<'_>,
    command: &Command,
    current: Option<&Stream>,
    result: &mut EnforcementResult,
) -> Result<(), DurabilityError> {
    let world_policy = sqlx::query(
        "SELECT 1 FROM game_character_roots r
         CROSS JOIN LATERAL game_platform_enforcement_jail_world(r.world_id) w
         WHERE r.character_id = $1::uuid",
    )
    .bind(&command.character_id)
    .fetch_optional(&mut **tx)
    .await?;
    if world_policy.is_none() {
        result.result_code = Code::Unsupported;
        return Ok(());
    }
    let now = result.decided_at_ms;
    let session: Option<(i16, i16)> = sqlx::query_as(
        "SELECT runtime_scope_kind, session_state FROM game_durability_reconnect_sessions
         WHERE character_id = $1::uuid AND account_id = $2::uuid AND session_state IN (1, 2)
           AND NOT security_revoked",
    )
    .bind(&command.character_id)
    .bind(&command.account_id)
    .fetch_optional(&mut **tx)
    .await?;
    if session.is_some_and(|(kind, _)| kind != 1) {
        result.result_code = Code::LifecycleConflict;
        return Ok(());
    }

    let previous_window = match current.map(|stream| (stream.view(now), stream)) {
        Some((StreamState::Active, stream)) => stream.end.map(|end| (stream.start, end)),
        Some((StreamState::Pending, stream)) => sqlx::query_as(
            "SELECT effective_at_ms, expires_at_ms FROM game_platform_enforcement_retained_jails
             WHERE sanction_stream_id = $1::uuid AND decision_revision = $2
               AND effective_at_ms <= $3 AND expires_at_ms > $3",
        )
        .bind(&command.sanction_stream_id)
        .bind(stream.revision)
        .bind(now)
        .fetch_optional(&mut **tx)
        .await?,
        _ => None,
    };
    apply(tx, &command.as_decision(), current, result).await?;
    if result.result_code == Code::PendingExpiry {
        return Ok(());
    }
    let installs = matches!(command.intent, Intent::Apply | Intent::Replace);
    let future = installs && result.stream_state == StreamState::Pending;
    if let (true, Some((start, end))) = (future, previous_window) {
        sqlx::query(
            "INSERT INTO game_platform_enforcement_retained_jails
                (sanction_stream_id, decision_revision, effective_at_ms, expires_at_ms)
             VALUES ($1::uuid, $2, $3, $4)
             ON CONFLICT (sanction_stream_id) DO UPDATE SET
                decision_revision = EXCLUDED.decision_revision,
                effective_at_ms = EXCLUDED.effective_at_ms, expires_at_ms = EXCLUDED.expires_at_ms",
        )
        .bind(&command.sanction_stream_id)
        .bind(command.decision_revision)
        .bind(start)
        .bind(end)
        .execute(&mut **tx)
        .await?;
    } else if current.is_some_and(|stream| stream.state == StreamState::Pending) {
        sqlx::query(
            "DELETE FROM game_platform_enforcement_retained_jails WHERE sanction_stream_id = $1::uuid",
        )
        .bind(&command.sanction_stream_id)
        .execute(&mut **tx)
        .await?;
    }

    let active = installs && result.stream_state == StreamState::Active;
    if active {
        remember_release(tx, &command.character_id, &command.account_id).await?;
    }
    let acknowledged: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT FROM game_platform_enforcement_jail_acks WHERE operation_id = $1::uuid)",
    )
    .bind(&command.operation_id)
    .fetch_one(&mut **tx)
    .await?;
    if acknowledged {
        result.runtime_effect = RuntimeEffect::OnlineApplied;
        return Ok(());
    }
    let release: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT FROM game_platform_enforcement_jail_releases
         WHERE character_id = $1::uuid AND account_id = $2::uuid)",
    )
    .bind(&command.character_id)
    .bind(&command.account_id)
    .fetch_one(&mut **tx)
    .await?;
    if future || (release && session.is_some_and(|(_, state)| state == 2)) {
        result.state = State::AcceptedPending;
        result.result_code = Code::PendingRuntime;
    } else if active {
        result.runtime_effect = RuntimeEffect::OnNextAdmission;
    }
    Ok(())
}

async fn remember_release(
    tx: &mut Tx<'_>,
    character: &str,
    account: &str,
) -> Result<(), DurabilityError> {
    sqlx::query(
        "INSERT INTO game_platform_enforcement_jail_releases(character_id, account_id)
         VALUES ($1::uuid, $2::uuid) ON CONFLICT(character_id) DO UPDATE SET account_id = EXCLUDED.account_id",
    )
    .bind(character)
    .bind(account)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

impl DurabilityRoot {
    /// Startup policy for a World. Existing jail obligations continue to be
    /// reconciled when Platform delivery is paused.
    pub async fn platform_jail_configured(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        world: crate::foundation::WorldId,
    ) -> Result<bool, DurabilityError> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        self.try_issue_semantic_pass()?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    let enabled = sqlx::query_scalar(
                        "SELECT EXISTS(SELECT FROM game_platform_enforcement_jail_worlds
                     WHERE world_id = encode($1,'hex')::uuid)",
                    )
                    .bind(world.as_bytes().as_slice())
                    .fetch_one(&mut *tx)
                    .await?;
                    commit_semantic_read(tx, deadline).await?;
                    Ok(enabled)
                })
            })
            .await
    }

    /// Install the current store decision through an exact Channel actor owner.
    /// The callback is synchronous so its runtime lock ends before SQL awaits.
    pub async fn reconcile_platform_jail(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        place: impl FnOnce(JailPlacement) -> JailPlacementResult + Send,
    ) -> Result<bool, DurabilityError> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let node = node.clone();
        let mut place = Some(place);
        self.try_issue_semantic_pass()?
            .run_with_context(&mut place, move |holder, deadline, place| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    lock_admission_relations(&mut tx).await?;
                    let Ok(account) = assert_session_fence(&mut tx, &fence, &node).await? else {
                        return Ok(false);
                    };
                    let place = place.take().ok_or(DurabilityError::InvalidStoredState)?;
                    if !reconcile(&mut tx, fence, &account, place).await? {
                        return Ok(false);
                    }
                    commit_semantic_transaction(tx, deadline).await?;
                    Ok(true)
                })
            })
            .await
    }
}

async fn reconcile(
    tx: &mut Tx<'_>,
    fence: CurrentCharacterItemFence,
    account: &str,
    place: impl FnOnce(JailPlacement) -> JailPlacementResult,
) -> Result<bool, DurabilityError> {
    let character = fence.character_id.as_bytes().as_slice();
    let current_live: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT FROM game_durability_reconnect_sessions
         WHERE game_session_id = encode($1,'hex')::uuid AND session_state = 2
           AND current_transport_ref IS NOT NULL AND NOT security_revoked)",
    )
    .bind(fence.game_session_id.as_bytes().as_slice())
    .fetch_one(&mut **tx)
    .await?;
    if !current_live {
        return Ok(false);
    }
    let world = fence.runtime_scope.world_id();
    let now: i64 = sqlx::query_scalar("SELECT game_platform_enforcement_now_ms()")
        .fetch_one(&mut **tx)
        .await?;
    if now <= 0 {
        return Err(DurabilityError::Unavailable);
    }
    let (active, release): (bool, bool) = sqlx::query_as(
        "SELECT game_platform_enforcement_jail_active(encode($1,'hex')::uuid, $2::uuid, $3),
         EXISTS (SELECT FROM game_platform_enforcement_jail_releases
          WHERE character_id = encode($1,'hex')::uuid AND account_id = $2::uuid)",
    )
    .bind(character)
    .bind(account)
    .bind(now)
    .fetch_one(&mut **tx)
    .await?;
    if !active && !release {
        return Ok(true);
    }
    let (x, y, floor): (i32, i32, i16) = sqlx::query_as(
        "SELECT CASE WHEN $2 THEN jail_x ELSE temple_x END,
                CASE WHEN $2 THEN jail_y ELSE temple_y END,
                CASE WHEN $2 THEN jail_floor ELSE temple_floor END
         FROM game_platform_enforcement_jail_world(encode($1,'hex')::uuid)",
    )
    .bind(world.as_bytes().as_slice())
    .bind(active)
    .fetch_one(&mut **tx)
    .await?;
    let cell = LastPositionCell { x, y, floor };
    let placement = if active {
        JailPlacement::Confine(cell)
    } else {
        JailPlacement::Release(cell)
    };
    let placed = match place(placement) {
        JailPlacementResult::Deferred => return Ok(false),
        JailPlacementResult::Present => None,
        JailPlacementResult::Relocated(placed) => Some(placed),
    };
    if let Some(placed) = placed {
        if placed.record.world_id != world || placed.record.cell != cell {
            return Err(DurabilityError::InvalidStoredState);
        }
        if upsert_last_position(
            tx,
            fence.character_id.as_bytes(),
            LastPositionKey {
                character_lease_generation: fence.character_lease_generation,
                write_sequence: placed.write_sequence,
            },
            &placed.record,
        )
        .await?
            != LastPositionWrite::Written
        {
            return Ok(false);
        }
    }
    if active && !release {
        let character: String = sqlx::query_scalar("SELECT encode($1, 'hex')::uuid::text")
            .bind(character)
            .fetch_one(&mut **tx)
            .await?;
        remember_release(tx, &character, account).await?;
    } else if !active {
        sqlx::query("DELETE FROM game_platform_enforcement_jail_releases WHERE character_id = encode($1,'hex')::uuid AND account_id = $2::uuid")
            .bind(character).bind(account).execute(&mut **tx).await?;
    }

    let pending: Vec<Vec<u8>> = sqlx::query_scalar(
        "SELECT r.command_bytes FROM game_platform_enforcement_receipts r
         JOIN game_platform_enforcement_streams s USING (sanction_stream_id)
         WHERE s.character_id = encode($1,'hex')::uuid AND s.account_id = $2::uuid
           AND s.profile = 'JAIL' AND r.pending_retry_at_ms IS NOT NULL
           AND NOT r.publication_stopped
           AND NOT EXISTS (SELECT FROM game_platform_enforcement_jail_acks a
                           WHERE a.operation_id = r.operation_id)
         ORDER BY r.pending_retry_at_ms, r.operation_id LIMIT 32",
    )
    .bind(character)
    .bind(account)
    .fetch_all(&mut **tx)
    .await?;
    for raw in pending {
        let command =
            Command::parse_for_decision(&raw).ok_or(DurabilityError::InvalidStoredState)?;
        let due = match command.intent {
            Intent::Apply | Intent::Replace => command
                .effective_at_ms
                .zip(command.expires_at_ms)
                .is_some_and(|(start, end)| active && start <= now && now < end),
            Intent::Revoke => true,
            Intent::Expire => {
                sqlx::query_scalar(
                    "SELECT expires_at_ms <= $2 OR state = 'REVOKED'
                 FROM game_platform_enforcement_streams WHERE sanction_stream_id = $1::uuid",
                )
                .bind(&command.sanction_stream_id)
                .bind(now)
                .fetch_one(&mut **tx)
                .await?
            }
        };
        if due {
            sqlx::query(
                "INSERT INTO game_platform_enforcement_jail_acks
                    (operation_id, game_session_id, connection_generation)
                 SELECT $1::uuid, encode($2,'hex')::uuid, $3::text::numeric
                 FROM game_platform_enforcement_streams WHERE sanction_stream_id = $4::uuid
                    AND decision_revision = $5
                 ON CONFLICT DO NOTHING",
            )
            .bind(&command.operation_id)
            .bind(fence.game_session_id.as_bytes().as_slice())
            .bind(fence.connection_generation.get().to_string())
            .bind(&command.sanction_stream_id)
            .bind(command.decision_revision)
            .execute(&mut **tx)
            .await?;
        }
    }
    Ok(true)
}
