//! The ADM owner uses the Character Service's offline lock order and commits
//! through the same transaction as the Game-owned authorization and receipt.
use super::{Change, DurabilityError, DurabilityRoot, Tx, in_session, trusted_now, world_transfer};
use crate::durability::SqlxFailureClass;
use oteryn_admin_contracts::{
    ErrorCode as E, PlacementOutcome, PlacementParams, PlacementResult, PreviewImpact,
    Request, digest, effect_intent_digest,
};

pub struct PreparedPlacement {
    result: PlacementResult,
    before_revision: String,
    name: String,
    now: i64,
    destination_fence: String,
    lease_generation: Option<String>,
}

impl PreparedPlacement {
    pub fn impact(&self, source_ownership_generation: u64) -> PreviewImpact {
        PreviewImpact::CharacterTransferPlacement {
            result: self.result.clone(),
            source_ownership_generation: source_ownership_generation.to_string(),
            destination_fence: self.destination_fence.clone(),
            character_lease_generation: self.lease_generation.clone(),
        }
    }

    pub fn result(&self) -> &PlacementResult {
        &self.result
    }
}

impl DurabilityRoot {
    /// Acquire the recovery and full admission fence before socket custody and
    /// target resolution. The admission lock ordering is shared by native writers.
    pub async fn lock_admin_placement(
        &self,
        tx: &mut Tx<'_>,
        params: &PlacementParams,
    ) -> Result<(), DurabilityError> {
        sqlx::query("SELECT pg_advisory_xact_lock_shared(hashtextextended('oteryn:character-recovery-admission',0))")
            .execute(&mut **tx)
            .await?;
        super::lock_service_operation(tx, params.transfer_operation_id.as_str()).await?;
        super::super::fresh_admission::lock_admission_portfolios(tx, &[params.account_id.as_str()], false, false).await
    }

    pub async fn prepare_admin_placement(
        &self,
        tx: &mut Tx<'_>,
        request: &Request,
        params: &PlacementParams,
    ) -> Result<Result<PreparedPlacement, E>, DurabilityError> {
        let account = params.account_id.as_str();
        let character = params.character_id.as_str();
        let (from_world, from_channel) = params.placement.source();
        let (world, channel) = params.placement.destination();
        let policy = params.transfer_policy_revision.as_str();
        let generation: Option<String> = sqlx::query_scalar(
            "SELECT recovery_generation::text FROM game_character_recovery_admissions a
             ORDER BY a.recovery_generation DESC LIMIT 1 FOR SHARE",
        )
        .fetch_optional(&mut **tx)
        .await?;
        let Some(generation) = generation else {
            return Err(DurabilityError::Unavailable);
        };
        let policy_allowed: bool = sqlx::query_scalar("SELECT game_character_lock_placement_policy($1::numeric,$2)")
            .bind(policy).bind(params.authorization.profile()).fetch_one(&mut **tx).await?;
        if !policy_allowed {
            return Ok(Err(E::AdmForbidden));
        }
        let binding = effect_intent_digest(request).map_err(|_| DurabilityError::Unavailable)?;
        let native_id_in_use: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT FROM game_character_service_receipts WHERE operation_id=$1::uuid)",
        ).bind(params.transfer_operation_id.as_str()).fetch_one(&mut **tx).await?;
        if native_id_in_use || super::operation_decided_by_another_profile(tx, params.transfer_operation_id.as_str()).await? {
            return Ok(Err(E::AdmIdempotencyConflict));
        }
        let closed_attempt: bool = sqlx::query_scalar(
            "SELECT game_character_placement_has_closed_attempt($1::uuid,$2)",
        )
        .bind(params.transfer_operation_id.as_str())
        .bind(&binding)
        .fetch_one(&mut **tx)
        .await?;
        if closed_attempt {
            return Ok(Err(E::AdmIdempotencyConflict));
        }
        let reserved: bool = sqlx::query_scalar(
            "SELECT EXISTS (
                SELECT FROM game_character_placement_reservations r
                WHERE r.reservation_ref=$1::uuid AND r.operation_id=$2::uuid AND r.intent_digest=$3
                  AND r.account_id=$4::uuid AND r.character_id=$5::uuid
                  AND r.from_world_id=$6::uuid AND r.world_id=$7::uuid
                  AND r.from_channel_id IS NOT DISTINCT FROM $8::uuid
                  AND r.channel_id IS NOT DISTINCT FROM $9::uuid
                  AND r.policy_revision=$10::numeric AND r.recovery_generation=$11::numeric
                  AND r.expires_at >= $12::text::timestamptz
                  AND NOT EXISTS(SELECT FROM game_character_placement_commits c WHERE c.reservation_ref=r.reservation_ref)
            )",
        )
        .bind(params.capacity_reservation_ref.as_str())
        .bind(params.transfer_operation_id.as_str())
        .bind(binding)
        .bind(account)
        .bind(character)
        .bind(from_world)
        .bind(world)
        .bind(from_channel)
        .bind(channel)
        .bind(policy)
        .bind(&generation)
        .bind(&request.expires_at)
        .fetch_one(&mut **tx).await?;
        if !reserved {
            return Ok(Err(E::AdmPreconditionFailed));
        }
        let root: Option<(String, String, i16, String)> = sqlx::query_as(
            "SELECT world_id::text,name,lifecycle,character_revision::text
             FROM game_character_roots WHERE character_id=$1::uuid AND account_id=$2::uuid FOR UPDATE",
        )
        .bind(character).bind(account).fetch_optional(&mut **tx).await?;
        let Some((current_world, name, lifecycle, before_revision)) = root else {
            return Ok(Err(E::AdmTargetNotFound));
        };
        if lifecycle != 1 || current_world != from_world
            || before_revision != params.expected_character_revision.as_str()
            || before_revision != params.expected_lifecycle_revision.as_str()
        {
            return Ok(Err(if request.dry_run { E::AdmPreconditionFailed } else { E::AdmPreviewStale }));
        }
        if in_session(tx, character, account).await? {
            return Ok(Err(E::AdmPreconditionFailed));
        }
        let now = trusted_now(tx, Some(account)).await?;
        let closed: bool = sqlx::query_scalar("SELECT game_account_closure_closed($1::uuid)")
            .bind(account).fetch_one(&mut **tx).await?;
        if closed {
            return Ok(Err(E::AdmPreconditionFailed));
        }
        match super::account_security(tx, &super::uuid_text(account)?, now).await? {
            super::Security::Allowed => {}
            super::Security::Refused => return Ok(Err(E::AdmPreconditionFailed)),
            super::Security::Unknown => return Err(DurabilityError::Unavailable),
        }
        let placement = if let (Some(from_channel), Some(channel)) = (from_channel, channel) {
            if !channel_move_allowed(tx, character, world, from_channel, channel).await? {
                return Ok(Err(E::AdmPreconditionFailed));
            }
            PlacementOutcome::TransferCharacterChannel {
                world_id: world.into(), from_channel_id: from_channel.into(), channel_id: channel.into(),
            }
        } else {
            if super::store_character_service_pending(tx, character).await?
                || world_transfer::refusal(self, tx, character, from_world, world, now).await?.is_some()
            {
                return Ok(Err(E::AdmPreconditionFailed));
            }
            PlacementOutcome::TransferCharacterWorld { from_world_id: from_world.into(), world_id: world.into() }
        };
        let Some(destination_fence) = destination_fence(tx, world, channel).await? else {
            return Ok(Err(E::AdmTargetUnavailable));
        };
        let lease_generation = sqlx::query_scalar(
            "SELECT lease_generation::text FROM game_durability_admission_character_guards WHERE character_id=$1::uuid",
        ).bind(character).fetch_optional(&mut **tx).await?;
        let (projection_epoch, projection_revision) = projection(tx, account).await?;
        let result = PlacementResult {
            account_id: account.into(), character_id: character.into(), recovery_generation: generation, placement,
            character_revision: successor(&before_revision)?,
            projection_epoch,
            projection_revision: successor(&projection_revision)?,
        };
        Ok(Ok(PreparedPlacement { result, before_revision, name, now, destination_fence, lease_generation }))
    }

    pub async fn commit_admin_placement(
        &self,
        tx: &mut Tx<'_>,
        params: &PlacementParams,
        prepared: PreparedPlacement,
    ) -> Result<PlacementResult, DurabilityError> {
        let operation = params.transfer_operation_id.as_str();
        let character = params.character_id.as_str();
        let account = params.account_id.as_str();
        let (from_world, from_channel) = params.placement.source();
        let (world, channel) = params.placement.destination();
        sqlx::query(
            "INSERT INTO game_character_placement_commits(operation_id,reservation_ref,old_revision,new_revision)
             VALUES($1::uuid,$2::uuid,$3::numeric,$4::numeric)",
        )
        .bind(operation)
        .bind(params.capacity_reservation_ref.as_str())
        .bind(&prepared.before_revision)
        .bind(&prepared.result.character_revision)
        .execute(&mut **tx).await?;
        if let (Some(from_channel), Some(channel)) = (from_channel, channel) {
            sqlx::query(
                "INSERT INTO game_character_channel_transfers
                 (character_id,operation_id,old_revision,new_revision,world_id,from_channel_id,channel_id,
                  occurred_at,purpose,old_name,new_name,old_lifecycle,new_lifecycle)
                 VALUES($1::uuid,$2::uuid,$3::numeric,$3::numeric+1,$4::uuid,$5::uuid,$6::uuid,
                        $7,'CHANNEL_TRANSFER',$8,$8,1,1)",
            )
            .bind(character).bind(operation).bind(&prepared.before_revision)
            .bind(world).bind(from_channel).bind(channel).bind(prepared.now).bind(&prepared.name)
            .execute(&mut **tx).await?;
            sqlx::query("INSERT INTO game_character_pending_channel_placements VALUES($1::uuid,$2::uuid)")
                .bind(character).bind(operation).execute(&mut **tx).await?;
            let updated = sqlx::query(
                "UPDATE game_character_roots SET character_revision=character_revision+1
                 WHERE character_id=$1::uuid AND world_id=$2::uuid AND character_revision=$3::numeric",
            )
            .bind(character).bind(world).bind(&prepared.before_revision).execute(&mut **tx).await?;
            if updated.rows_affected() != 1 {
                return Err(DurabilityError::InvalidStoredState);
            }
        } else {
            let change = Change {
                character, operation: Some(operation), purpose: "WORLD_TRANSFER",
                store_purchase: None, sex_change: None, revision: &prepared.before_revision,
                old_name: &prepared.name, new_name: &prepared.name, old_lifecycle: 1, new_lifecycle: 1,
                worlds: Some((from_world, world)), now: prepared.now,
            };
            world_transfer::commit(tx, &change, (from_world, world), true).await?;
            super::super::fresh_admission_composition::rebind_offline_world(
                tx, self, account, character, (from_world, world), prepared.now,
            ).await?;
        }
        let actual = projection(tx, account).await?;
        if actual != (prepared.result.projection_epoch.clone(), prepared.result.projection_revision.clone()) {
            return Err(DurabilityError::InvalidStoredState);
        }
        Ok(prepared.result)
    }
}

pub fn placement_lock_busy(error: &DurabilityError) -> bool {
    matches!(error, DurabilityError::Database(SqlxFailureClass::RetryableStatement))
}

async fn channel_move_allowed(
    tx: &mut Tx<'_>,
    character: &str,
    world: &str,
    from: &str,
    to: &str,
) -> Result<bool, DurabilityError> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (
            SELECT FROM game_channel_switch_status($1::uuid,$2::uuid) s
            WHERE s.last_channel_id=$3::uuid AND s.cooldown_left_ms=0
        ) AND NOT EXISTS (
            SELECT FROM game_character_pending_channel_placements WHERE character_id=$1::uuid
        ) AND EXISTS (
            SELECT FROM game_channel_pvp_types WHERE world_id=$2::uuid AND channel_id=$4::uuid
        ) AND NOT game_channel_full($1::uuid,$2::uuid,$4::uuid)
          AND game_channel_switch_lock($1::uuid,$2::uuid,$4::uuid) IS NULL",
    )
    .bind(character).bind(world).bind(from).bind(to).fetch_one(&mut **tx).await?)
}

async fn destination_fence(
    tx: &mut Tx<'_>,
    world: &str,
    channel: Option<&str>,
) -> Result<Option<String>, DurabilityError> {
    let row: Option<(String, String, String, String)> = sqlx::query_as(
        "SELECT a.channel_id::text,a.ownership_generation::text,
                a.holder_registration_revision::text,g.publication_revision::text
         FROM game_runtime_scope_assignments a
         JOIN game_durability_admission_runtime_guards g USING(scope_key,ownership_generation)
         WHERE a.scope_kind=1 AND a.world_id=$1::uuid AND ($2::uuid IS NULL OR a.channel_id=$2::uuid)
           AND a.state=1 AND g.ready AND game_runtime_scope_assignment_observation_valid(a.scope_key)
           AND game_node_lock_current_registration(a.holder_node_id,a.holder_registration_revision)
           AND NOT EXISTS (SELECT FROM admin_world_admission w WHERE w.world_id=a.world_id AND w.state<>'open')
           AND NOT EXISTS (SELECT FROM game_world_reset_jobs w WHERE w.world_id=a.world_id AND w.phase='RETIRING')
         ORDER BY a.channel_id LIMIT 1 FOR SHARE OF a,g",
    )
    .bind(world).bind(channel).fetch_optional(&mut **tx).await?;
    row.map(|fence| digest(&fence).map_err(|_| DurabilityError::InvalidStoredState)).transpose()
}

async fn projection(tx: &mut Tx<'_>, account: &str) -> Result<(String, String), DurabilityError> {
    Ok(sqlx::query_as(
        "SELECT e.projection_epoch::text,coalesce(v.revision,0)::text
         FROM game_character_account_projection_epoch e
         LEFT JOIN game_character_service_revisions v ON v.account_id=$1::uuid WHERE e.epoch_scope=1",
    )
    .bind(account).fetch_one(&mut **tx).await?)
}

fn successor(revision: &str) -> Result<String, DurabilityError> {
    revision.parse::<u64>().ok().and_then(|v| v.checked_add(1))
        .map(|v| v.to_string()).ok_or(DurabilityError::InvalidStoredState)
}
