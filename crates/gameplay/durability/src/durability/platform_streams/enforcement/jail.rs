//! Authoritative jail windows and channel-owner receipts.
use super::*;
use crate::durability::character_last_position::{
    FinalLastPosition, LastPositionCell, LastPositionKey, LastPositionWrite, load_last_position,
    upsert_last_position,
};
use crate::durability::character_progression::assert_session_fence;
use crate::durability::db::{commit_semantic_read, lock_admission_relations};
use crate::durability::item_transfer::CurrentCharacterItemFence;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JailPlacement {
    Confine {
        cell: LastPositionCell,
        position_persisted: bool,
    },
    Release(LastPositionCell),
}

#[derive(Debug, Clone, Copy)]
pub enum JailPlacementResult {
    Present,
    Relocated(FinalLastPosition),
    Deferred,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JailReconciliation {
    Confined,
    Unrestricted,
    NoWork,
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
    let session: Option<(i16, bool)> = sqlx::query_as(
        "SELECT s.runtime_scope_kind, s.session_state = 2 AND s.current_transport_ref IS NOT NULL
         FROM game_durability_reconnect_sessions s JOIN game_character_roots r USING (character_id)
         WHERE s.character_id = $1::uuid AND s.account_id = $2::uuid AND s.session_state IN (1, 2)
           AND s.world_id = r.world_id AND NOT s.security_revoked",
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
    let release: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT FROM game_platform_enforcement_jail_releases
         WHERE character_id = $1::uuid AND account_id = $2::uuid)",
    )
    .bind(&command.character_id)
    .bind(&command.account_id)
    .fetch_one(&mut **tx)
    .await?;
    let needs_owner = active || (release && command.intent != Intent::Apply);
    if future || (needs_owner && session.is_some_and(|(_, live)| live)) {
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
        self.issue_semantic_pass_in_turn()
            .await?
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
        require_fence: bool,
        place: impl FnOnce(JailPlacement) -> JailPlacementResult + Send,
    ) -> Result<JailReconciliation, DurabilityError> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        // Nearly nobody is jailed. A read connection says so without the write connection.
        if !require_fence
            && self.has_read_connections()
            && !self
                .run_look_in_turn(recovery.clone(), move |tx| {
                    Box::pin(async move { has_obligation(tx, fence).await })
                })
                .await?
        {
            return Ok(JailReconciliation::NoWork);
        }
        let node = node.clone();
        let mut place = Some(place);
        self.issue_semantic_pass_in_turn()
            .await?
            .run_with_context(&mut place, move |holder, deadline, place| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    if !require_fence && !has_obligation(&mut tx, fence).await? {
                        commit_semantic_read(tx, deadline).await?;
                        return Ok(JailReconciliation::NoWork);
                    }
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    lock_admission_relations(&mut tx).await?;
                    let Ok(account) = assert_session_fence(&mut tx, &fence, &node).await? else {
                        return Ok(JailReconciliation::Deferred);
                    };
                    let place = place.take().ok_or(DurabilityError::InvalidStoredState)?;
                    let generation = i64::try_from(recovery.recovery_generation)
                        .map_err(|_| DurabilityError::InvalidStoredState)?;
                    let outcome = reconcile(&mut tx, fence, &account, generation, place).await?;
                    if outcome == JailReconciliation::Deferred {
                        return Ok(outcome);
                    }
                    commit_semantic_transaction(tx, deadline).await?;
                    Ok(outcome)
                })
            })
            .await
    }
}

async fn has_obligation(
    tx: &mut Tx<'_>,
    fence: CurrentCharacterItemFence,
) -> Result<bool, DurabilityError> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (
           SELECT FROM game_character_roots r WHERE r.character_id = encode($1,'hex')::uuid
           AND (game_platform_enforcement_jail_active(
                  r.character_id, r.account_id, game_platform_enforcement_now_ms())
                OR EXISTS (SELECT FROM game_platform_enforcement_jail_releases j
                           WHERE j.character_id = r.character_id AND j.account_id = r.account_id))
         )",
    )
    .bind(fence.character_id.as_bytes().as_slice())
    .fetch_one(&mut **tx)
    .await?)
}

async fn reconcile(
    tx: &mut Tx<'_>,
    fence: CurrentCharacterItemFence,
    account: &str,
    generation: i64,
    place: impl FnOnce(JailPlacement) -> JailPlacementResult,
) -> Result<JailReconciliation, DurabilityError> {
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
        return Ok(JailReconciliation::Deferred);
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
        return Ok(JailReconciliation::Unrestricted);
    }
    let pending = pending_completions(tx, character, account, now, !active).await?;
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
        let position_persisted = load_last_position(tx, fence.character_id)
            .await?
            .is_some_and(|stored| {
                stored.record.world_id == world
                    && stored.record.cell == cell
                    && stored.key.character_lease_generation == fence.character_lease_generation
            });
        JailPlacement::Confine {
            cell,
            position_persisted,
        }
    } else {
        JailPlacement::Release(cell)
    };
    let placed = match place(placement) {
        JailPlacementResult::Deferred => return Ok(JailReconciliation::Deferred),
        JailPlacementResult::Present => {
            if !matches!(
                placement,
                JailPlacement::Confine {
                    position_persisted: true,
                    ..
                }
            ) {
                return Err(DurabilityError::InvalidStoredState);
            }
            None
        }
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
            return Ok(JailReconciliation::Deferred);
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

    for completion in pending {
        let current = stream(tx, &completion.command.sanction_stream_id)
            .await?
            .ok_or(DurabilityError::InvalidStoredState)?;
        let mut terminal = result(
            &completion.identity,
            &completion.previous.command_digest,
            generation,
            now,
            Some(&current),
            Code::Ok,
        );
        terminal.receipt_revision = completion
            .previous
            .receipt_revision
            .checked_add(1)
            .ok_or(DurabilityError::InvalidStoredState)?;
        apply(
            tx,
            &completion.command.as_decision(),
            Some(&current),
            &mut terminal,
        )
        .await?;
        if terminal.state == State::AcceptedPending {
            return Err(DurabilityError::InvalidStoredState);
        }
        terminal.runtime_effect = RuntimeEffect::OnlineApplied;
        persist(tx, &completion.identity, &completion.raw, &terminal, false).await?;
    }
    Ok(if active {
        JailReconciliation::Confined
    } else {
        JailReconciliation::Unrestricted
    })
}

struct PendingCompletion {
    raw: Vec<u8>,
    command: Command,
    identity: CommandIdentity,
    previous: EnforcementResult,
}

async fn pending_completions(
    tx: &mut Tx<'_>,
    character: &[u8],
    account: &str,
    now: i64,
    releasing: bool,
) -> Result<Vec<PendingCompletion>, DurabilityError> {
    let pending = sqlx::query(
        "SELECT r.command_bytes, r.result_bytes, s.decision_revision, s.state, s.expires_at_ms
         FROM game_platform_enforcement_receipts r
         JOIN game_platform_enforcement_streams s USING (sanction_stream_id)
         WHERE s.character_id = encode($1,'hex')::uuid AND s.account_id = $2::uuid
           AND s.profile = 'JAIL' AND r.pending_retry_at_ms IS NOT NULL
           AND NOT r.publication_stopped
         ORDER BY r.pending_retry_at_ms, r.operation_id",
    )
    .bind(character)
    .bind(account)
    .fetch_all(&mut **tx)
    .await?;
    let mut completions = Vec::new();
    for row in pending {
        let raw: Vec<u8> = row.try_get("command_bytes")?;
        let command =
            Command::parse_for_decision(&raw).ok_or(DurabilityError::InvalidStoredState)?;
        if command.decision_revision != row.try_get::<i64, _>("decision_revision")? {
            continue;
        }
        let stream_state: &str = row.try_get("state")?;
        let due = match command.intent {
            Intent::Apply | Intent::Replace => {
                let expired_replacement = command.intent == Intent::Replace
                    && releasing
                    && command.expires_at_ms.is_some_and(|end| end <= now);
                expired_replacement
                    || command
                        .effective_at_ms
                        .zip(command.expires_at_ms)
                        .is_some_and(|(start, end)| {
                            matches!(stream_state, "PENDING" | "ACTIVE")
                                && start <= now
                                && now < end
                        })
            }
            Intent::Revoke => true,
            Intent::Expire => {
                matches!(stream_state, "EXPIRED" | "REVOKED")
                    || row
                        .try_get::<Option<i64>, _>("expires_at_ms")?
                        .is_some_and(|end| end <= now)
            }
        };
        if due {
            let identity =
                CommandIdentity::parse(&raw).ok_or(DurabilityError::InvalidStoredState)?;
            // The stream consumer takes these locks before admission. Try them
            // here so a racing consumer can finish without a lock-order cycle.
            if !lock_decision(tx, &identity, true).await? {
                return Err(DurabilityError::Unavailable);
            }
            let previous = EnforcementResult::parse(row.try_get("result_bytes")?)
                .ok_or(DurabilityError::InvalidStoredState)?;
            completions.push(PendingCompletion {
                raw,
                command,
                identity,
                previous,
            });
        }
    }
    Ok(completions)
}
