//! Admitted timed-item commands. Command receipt and every item/fee write share one transaction.
use super::character_authority::{ReconciledCharacterAuthority, assert_recovery_fence};
use super::character_progression::{
    CurrentCharacterGameplayFence, assert_gameplay_fence, observe_gameplay_fence, uuid_text,
};
use super::db::{begin_type2_transaction, lock_admission_relations};
use super::item_fee_burn::FeeChangeFacts;
use super::item_mint_audit::check_uuid_v7;
use super::item_timed_state::{
    self as timed, TimedCheckpointRequest, TimedDefinitionFacts, TimedExpiryRequest,
    TimedExpiryTarget, TimedWriteError,
};
use super::runtime_scope_assignment::NodeIncarnationProof;
use super::{DurabilityError, DurabilityRoot};
use crate::foundation::{GameSessionId, RuntimeScopeRefV1};
use oteryn_protocol_oteryn::timed_item::{
    TimedDisposition, TimedItemResult, decode_timed_item_result_with_refusal_revision,
    encode_timed_item_result_with_refusal_revision,
};
use sqlx::{PgConnection, Row};

mod execute;
mod queued;
mod repair;
use execute::apply;
pub use queued::{SpentCharges, WornTime};

#[derive(Debug, Clone)]
pub enum TimedOperation {
    Inspect,
    Use {
        elapsed_ms: u64,
    },
    /// Server monotonic time only. The owner checks expiry each second and checkpoints at the accepted 60-second cadence.
    Advance(u64),
    Repair(Box<FeeChangeFacts>),
}

#[derive(Debug, Clone)]
pub struct TimedRequest {
    pub transaction_id: [u8; 16],
    pub content_digest: [u8; 32],
    pub event_id: [u8; 16],
    pub binding: [u8; 32],
    pub item: [u8; 16],
    pub expected_revision: u64,
    pub definition: TimedDefinitionFacts,
    pub target: Option<TimedExpiryTarget>,
    pub operation: TimedOperation,
    pub occurred_at_unix_ms: i64,
}

pub(super) type Result<T> = std::result::Result<T, TimedWriteError>;

pub(super) async fn receipt(
    connection: &mut PgConnection,
    session: GameSessionId,
    transaction: [u8; 16],
    binding: [u8; 32],
) -> Result<Option<TimedItemResult>> {
    let row = sqlx::query("SELECT request_binding,result FROM game_item_timed_commands WHERE transaction_id=encode($1,'hex')::uuid AND session_id=encode($2,'hex')::uuid")
        .bind(transaction.as_slice()).bind(session.as_bytes().as_slice()).fetch_optional(connection).await?;
    row.map(|row| {
        if row.try_get::<Vec<u8>, _>("request_binding")? != binding {
            return Err(TimedWriteError::ConflictingWrite);
        }
        decode_timed_item_result_with_refusal_revision(&row.try_get::<Vec<u8>, _>("result")?)
            .map_err(|_| DurabilityError::InvalidStoredState.into())
    })
    .transpose()
}

/// Join a protective charge (including last-charge expiry) to the fenced field hit.
/// The caller retains the entire field cycle across uncertain COMMIT, so replay never
/// consumes a second charge. The ordinary timed Item consumer owns every write.
pub async fn consume_field_protection_in_transaction(
    tx: &mut super::item_mint_audit::Type2Transaction<'_>,
    write: &super::spell_item_transaction::StandingTileWrite<'_>,
    character_revision: u64,
    cycle: [u8; 32],
    request: &TimedRequest,
) -> Result<TimedItemResult> {
    let read = write.read();
    read.check_transaction(tx)
        .await
        .map_err(|_| TimedWriteError::AuthorityRejected)?;
    let item = read.fence();
    let fence = CurrentCharacterGameplayFence {
        character_id: item.character_id,
        game_session_id: item.game_session_id,
        connection_generation: item.connection_generation,
        character_lease_generation: item.character_lease_generation,
        runtime_scope: item.runtime_scope,
        scope_ownership_generation: item.scope_ownership_generation,
        expected_character_revision: crate::domain::CharacterRevision::new(character_revision)
            .map_err(|_| TimedWriteError::InvalidInput)?,
    };
    let equipped: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_character_equipment_slots WHERE character_id=encode($1,'hex')::uuid AND item_instance_id=encode($2,'hex')::uuid)")
        .bind(item.character_id.as_bytes().as_slice()).bind(request.item.as_slice()).fetch_one(&mut ***tx).await?;
    if !equipped
        || request.content_digest != read.content_digest()
        || !matches!(request.operation, TimedOperation::Use { elapsed_ms: 0 })
    {
        return Err(TimedWriteError::AuthorityRejected);
    }
    sqlx::query("INSERT INTO game_player_field_charge_writes(cycle,item_instance_id,expected_revision,victim,game_session_id) VALUES($1,encode($2,'hex')::uuid,$3::text::numeric,encode($4,'hex')::uuid,encode($5,'hex')::uuid)")
        .bind(cycle.as_slice()).bind(request.item.as_slice()).bind(request.expected_revision.to_string()).bind(item.character_id.as_bytes().as_slice()).bind(item.game_session_id.as_bytes().as_slice()).execute(&mut ***tx).await?;
    // Check each complete one-item shape before the next pulse. The cycle/proof
    // foreign keys remain deferred until the final HP successor is receipted.
    sqlx::query("SET CONSTRAINTS game_item_timed_state_write_consistent DEFERRED")
        .execute(&mut ***tx)
        .await?;
    let result = apply(tx, &fence, request, None).await?;
    sqlx::query("SET CONSTRAINTS game_item_timed_state_write_consistent IMMEDIATE")
        .execute(&mut ***tx)
        .await?;
    Ok(result)
}

/// Spend a charge on the exact victim proven by the swing and equipment owner.
pub async fn consume_combat_protection_in_transaction(
    tx: &mut super::item_mint_audit::Type2Transaction<'_>,
    equipment: &super::character_equipment::EquipmentAuthority,
    hit: crate::foundation::CommandRef,
    ordinal: u16,
    request: &TimedRequest,
) -> Result<bool> {
    let fence = super::character_equipment::combat_charge_fence(tx, equipment, request).await?;
    let equipped: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_character_equipment_slots WHERE character_id=encode($1,'hex')::uuid AND item_instance_id=encode($2,'hex')::uuid)")
        .bind(fence.character_id.as_bytes().as_slice()).bind(request.item.as_slice()).fetch_one(&mut ***tx).await?;
    if !equipped {
        return Err(TimedWriteError::NotHeld);
    }
    sqlx::query("INSERT INTO game_pvp_swing_charge_writes(game_session_id,command_id,ordinal,victim,victim_session,item_instance_id,expected_revision) VALUES(encode($1,'hex')::uuid,$2::text::numeric,$3,encode($4,'hex')::uuid,encode($5,'hex')::uuid,encode($6,'hex')::uuid,$7::text::numeric)")
        .bind(hit.game_session_id().as_bytes().as_slice()).bind(hit.command_id().get().to_string()).bind(i32::from(ordinal)).bind(fence.character_id.as_bytes().as_slice()).bind(fence.game_session_id.as_bytes().as_slice()).bind(request.item.as_slice()).bind(request.expected_revision.to_string()).execute(&mut ***tx).await?;
    let result = apply(tx, &fence, request, None).await?;
    if result.disposition != TimedDisposition::Ok {
        return Err(TimedWriteError::ConflictingWrite);
    }
    Ok(result.retired)
}

impl DurabilityRoot {
    /// A bounded lazy-row read under current gameplay authority; used by the owner clock.
    pub async fn read_timed_row(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
        item: [u8; 16],
    ) -> Result<Option<timed::StoredTimedState>> {
        self.read_timed_row_in_scope(authority, node, fence, item, None)
            .await
    }

    pub async fn read_timed_row_in_scope(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
        item: [u8; 16],
        house_origin: Option<[u8; 16]>,
    ) -> Result<Option<timed::StoredTimedState>> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| TimedWriteError::AuthorityRejected)?;
        let node = node.clone();
        // The write that follows compares the revision this look returns.
        self.run_look_once(recovery, move |tx| {
            Box::pin(async move {
                if !observe_timed_fence(tx, &fence, &node, house_origin).await? {
                    return Ok(Err(TimedWriteError::AuthorityRejected));
                }
                Ok(Ok(timed::load_timed_state(tx, &item)
                    .await
                    .map_err(as_storage)?))
            })
        })
        .await?
    }

    /// Replay before handle/content resolution, including committed-but-unacknowledged commands.
    pub async fn read_timed_command(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        session: GameSessionId,
        transaction: [u8; 16],
        binding: [u8; 32],
    ) -> Result<Option<TimedItemResult>> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| TimedWriteError::AuthorityRejected)?;
        self.try_issue_semantic_pass()?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_type2_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    super::db::lock_session_writers(&mut tx, session).await?;
                    match receipt(&mut tx, session, transaction, binding).await {
                        Ok(value) => {
                            tx.commit_read(deadline).await?;
                            Ok(Ok(value))
                        }
                        Err(TimedWriteError::Unavailable(error)) => Err(error),
                        Err(error) => Ok(Err(error)),
                    }
                })
            })
            .await?
    }

    /// Atomic consumption/expiry/repair, under the existing recovery, session, lease and scope fence.
    pub async fn commit_timed_action(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
        request: TimedRequest,
    ) -> Result<TimedItemResult> {
        self.commit_timed_action_in_scope(authority, node, fence, request, None)
            .await
    }

    /// Private scopes admit only server-owned elapsed equipment time.
    pub async fn commit_timed_action_in_scope(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
        request: TimedRequest,
        house_origin: Option<[u8; 16]>,
    ) -> Result<TimedItemResult> {
        if (house_origin.is_some()
            || matches!(fence.runtime_scope, RuntimeScopeRefV1::Instance { .. }))
            && !matches!(request.operation, TimedOperation::Advance(_))
        {
            return Err(TimedWriteError::InvalidInput);
        }
        if check_uuid_v7(&request.transaction_id).is_err()
            || check_uuid_v7(&request.event_id).is_err()
            || check_uuid_v7(&request.item).is_err()
            || request.occurred_at_unix_ms <= 0
        {
            return Err(TimedWriteError::InvalidInput);
        }
        let recovery = authority
            .record_for(self)
            .map_err(|_| TimedWriteError::AuthorityRejected)?;
        let node = node.clone();
        self.try_issue_semantic_pass()?.run(move |holder, deadline| Box::pin(async move {
            let mut tx = begin_type2_transaction(holder, deadline).await?;
            assert_recovery_fence(&mut tx, &recovery).await?;
            lock_admission_relations(&mut tx).await?;
            let inspect = matches!(request.operation, TimedOperation::Inspect);
            if !inspect {
                sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended(encode($1,'hex'),158))")
                    .bind(request.transaction_id.as_slice()).execute(&mut **tx).await?;
                let replay = match receipt(&mut tx, fence.game_session_id, request.transaction_id, request.binding).await {
                    Ok(replay) => replay,
                    Err(TimedWriteError::Unavailable(error)) => return Err(error),
                    Err(error) => return Ok(Err(error)),
                };
                if let Some(result) = replay {
                    tx.commit(deadline).await?;
                    return Ok(Ok(result));
                }
            }
            if !assert_timed_fence(&mut tx, &fence, &node, house_origin).await? {
                return Ok(Err(TimedWriteError::AuthorityRejected));
            }
            let item_fence = fence.item_fence();
            let origin_channel = match (house_origin, fence.runtime_scope) {
                (Some(origin), _) => {
                    if super::character_equipment::assert_house_equipment_content(
                        &mut tx, &node, &item_fence, origin, request.content_digest,
                        super::character_equipment::HouseEquipmentAccess::Clock,
                    ).await.is_err() {
                        return Ok(Err(TimedWriteError::AuthorityRejected));
                    }
                    Some(origin)
                }
                (None, RuntimeScopeRefV1::Instance { .. }) => {
                    let Ok(origin) = super::character_equipment::activity_clock_origin_in_transaction(
                        &mut tx, &recovery, &node, &item_fence, request.content_digest,
                    ).await else {
                        return Ok(Err(TimedWriteError::AuthorityRejected));
                    };
                    Some(origin)
                }
                (None, RuntimeScopeRefV1::Channel { .. }) => {
                    if super::character_equipment::assert_current_equipment_in_transaction(
                        &mut tx, &recovery, &node, &item_fence, None, request.content_digest,
                    ).await.is_err() {
                        return Ok(Err(TimedWriteError::AuthorityRejected));
                    }
                    None
                }
            };
            let result = if inspect {
                execute::inspect(&mut tx, &fence, &request).await
            } else {
                apply(&mut tx, &fence, &request, origin_channel).await
            };
            let result = match result {
                Ok(result) => result,
                Err(TimedWriteError::Unavailable(error)) => return Err(error),
                Err(error) => return Ok(Err(error)),
            };
            if inspect {
                tx.commit(deadline).await?;
                return Ok(Ok(result));
            }
            let bytes = encode_timed_item_result_with_refusal_revision(result)
                .map_err(|_| DurabilityError::InvalidStoredState)?;
            sqlx::query("INSERT INTO game_item_timed_commands(transaction_id,session_id,character_id,item_instance_id,request_binding,result) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid,$5,$6)")
                .bind(request.transaction_id.as_slice()).bind(fence.game_session_id.as_bytes().as_slice()).bind(fence.character_id.as_bytes().as_slice()).bind(request.item.as_slice()).bind(request.binding.as_slice()).bind(bytes).execute(&mut **tx).await?;
            tx.commit(deadline).await?;
            Ok(Ok(result))
        })).await?
    }
}

async fn assert_timed_fence(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    fence: &CurrentCharacterGameplayFence,
    node: &NodeIncarnationProof,
    house_origin: Option<[u8; 16]>,
) -> std::result::Result<bool, DurabilityError> {
    if let Some(origin) = house_origin {
        let house = super::house_hireling::fence::assert_house_custody_fence(
            tx,
            node,
            &fence.item_fence(),
            origin,
        )
        .await?;
        return Ok(house.is_some() && revision_is_current(tx, fence).await?);
    }
    Ok(assert_gameplay_fence(tx, fence, node).await?.is_ok())
}

/// [`assert_timed_fence`] without row locks, for a look.
async fn observe_timed_fence(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    fence: &CurrentCharacterGameplayFence,
    node: &NodeIncarnationProof,
    house_origin: Option<[u8; 16]>,
) -> std::result::Result<bool, DurabilityError> {
    if let Some(origin) = house_origin {
        let house = super::house_hireling::fence::observe_house_custody_fence(
            tx,
            node,
            &fence.item_fence(),
            origin,
        )
        .await?;
        return Ok(house.is_some() && revision_is_current(tx, fence).await?);
    }
    Ok(observe_gameplay_fence(tx, fence, node).await?.is_ok())
}

async fn revision_is_current(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    fence: &CurrentCharacterGameplayFence,
) -> std::result::Result<bool, DurabilityError> {
    let revision: String = sqlx::query_scalar(
            "SELECT character_revision::text FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid",
        ).bind(fence.character_id.as_bytes().as_slice()).fetch_one(&mut **tx).await?;
    Ok(revision
        .parse::<u64>()
        .map_err(|_| DurabilityError::InvalidStoredState)?
        == fence.expected_character_revision.get())
}

fn as_storage(error: TimedWriteError) -> DurabilityError {
    match error {
        TimedWriteError::Unavailable(error) => error,
        _ => DurabilityError::InvalidStoredState,
    }
}
