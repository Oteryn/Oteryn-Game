//! Durable proof and settlement state for authored Collect transitions.
use std::{future::Future, sync::Arc};

use oteryn_gameplay_quests::quest::authored_bindings::collection::Collection;
use sqlx::Row;

use super::{StoredResult, authored_admission, collection};
use crate::{
    durability::{
        DurabilityRoot,
        item_loop_move::{OPERATION_DROP, depot_search_retrieve::mail_receipt_binding},
        item_transfer::CurrentCharacterItemFence,
    },
    domain::CharacterId,
    foundation::{CommandId, CommandRef, GameSessionId},
};

#[derive(Clone)]
pub struct OwedCollect {
    pub origin: CommandRef,
    pub transition_key: String,
}

impl DurabilityRoot {
    /// Upgrade recovery for a custody receipt committed before the outcome
    /// table existed.  The immutable command and the caller's original fence
    /// are re-proved before the missing decision is recorded.
    pub async fn probe_recovered_quest_collect(
        &self,
        authority: &super::ReconciledCharacterAuthority<'_, '_>,
        node: &super::NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        command: CommandRef,
        receipt: RecoverableCollectReceipt,
    ) -> super::Result<()> {
        if command.game_session_id() != fence.game_session_id {
            return Err(super::CharacterProgressionError::AuthorityRejected);
        }
        let recovery = authority
            .record_for(self)
            .map_err(|_| super::CharacterProgressionError::AuthorityRejected)?;
        let node = node.clone();
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = super::begin_semantic_transaction(holder, deadline).await?;
                    // The receipt is immutable. Only eligible legacy receipts need
                    // the writer fence for a decision from current character state.
                    let Some(reconstruction) =
                        prepare_recovered_collect(&mut tx, &fence, command, receipt).await?
                    else {
                        super::super::db::commit_semantic_read(tx, deadline).await?;
                        return Ok(Ok(()));
                    };
                    super::assert_recovery_fence(&mut tx, &recovery).await?;
                    super::lock_admission_relations(&mut tx).await?;
                    if crate::durability::character_progression::assert_item_only_fence(
                        &mut tx, &fence, &node,
                    )
                    .await?
                    .is_err()
                    {
                        return Ok(Err(super::CharacterProgressionError::AuthorityRejected));
                    }
                    reconstruction.record(&mut tx, &fence, command).await?;
                    super::commit_semantic_transaction(tx, deadline).await?;
                    Ok(Ok(()))
                })
            })
            .await?
    }

    pub async fn read_owed_quest_collects(
        &self,
        character: CharacterId,
        limit: i64,
    ) -> StoredResult<Vec<OwedCollect>> {
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = super::super::db::begin_observation_transaction(holder, deadline).await?;
                    let rows = sqlx::query("SELECT game_session_id::text,command_id::text,transition_key FROM game_quest_collect_outcome WHERE character_id=encode($1,'hex')::uuid AND state=1 ORDER BY decided_at LIMIT $2")
                        .bind(character.as_bytes().as_slice()).bind(limit)
                        .fetch_all(&mut *tx).await?;
                    let mut owed = Vec::with_capacity(rows.len());
                    for row in rows {
                        let session: String = row.try_get("game_session_id")?;
                        let command: String = row.try_get("command_id")?;
                        owed.push(OwedCollect {
                            origin: CommandRef::new(
                                GameSessionId::decode(&super::super::item_mint::uuid_text(&session)?).map_err(|_| crate::durability::DurabilityError::InvalidStoredState)?,
                                CommandId::new(command.parse::<u64>().map_err(|_| crate::durability::DurabilityError::InvalidStoredState)?).map_err(|_| crate::durability::DurabilityError::InvalidStoredState)?,
                            ),
                            transition_key: row.try_get("transition_key")?,
                        });
                    }
                    super::super::db::commit_semantic_read(tx, deadline).await?;
                    Ok(owed)
                })
            }).await
    }

    /// Read only Collect obligations created by one custody command.  Foreground
    /// acknowledgement must never be coupled to older work for the Character.
    pub async fn read_command_owed_quest_collects(
        &self,
        character: CharacterId,
        origin: CommandRef,
    ) -> StoredResult<Vec<OwedCollect>> {
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = super::super::db::begin_observation_transaction(holder, deadline).await?;
                    let rows = sqlx::query("SELECT transition_key FROM game_quest_collect_outcome WHERE character_id=encode($1,'hex')::uuid AND game_session_id=encode($2,'hex')::uuid AND command_id=$3::text::numeric AND state=1 ORDER BY transition_key LIMIT 64")
                        .bind(character.as_bytes().as_slice())
                        .bind(origin.game_session_id().as_bytes().as_slice())
                        .bind(origin.command_id().get().to_string())
                        .fetch_all(&mut *tx).await?;
                    let owed = rows
                        .into_iter()
                        .map(|row| Ok(OwedCollect { origin, transition_key: row.try_get("transition_key")? }))
                        .collect::<StoredResult<Vec<_>>>()?;
                    super::super::db::commit_semantic_read(tx, deadline).await?;
                    Ok(owed)
                })
            })
            .await
    }
}

#[derive(Clone)]
pub struct CollectTrackGuard {
    pub key: String,
    pub initial: i64,
    pub minimum: i64,
    pub maximum: i64,
}

#[derive(Clone)]
pub struct CollectProbeStage {
    pub collection: Collection,
    pub guards: Vec<CollectTrackGuard>,
    pub minimum_level: u32,
    pub prerequisites: Vec<String>,
}

#[derive(Clone)]
pub struct CollectProbe {
    pub stages: Vec<CollectProbeStage>,
}

tokio::task_local! {
    static COLLECT_PROBE: Arc<CollectProbe>;
    static OWED_REQUEST: OwedRequest;
}

fn active_collect_probe() -> Option<Arc<CollectProbe>> {
    COLLECT_PROBE
        .try_with(|probe| (!probe.stages.is_empty()).then(|| Arc::clone(probe)))
        .ok()
        .flatten()
}

#[derive(Clone)]
pub struct OwedRequest {
    pub origin: CommandRef,
    pub transition_key: String,
    pub definition_identity: [u8; 32],
}

pub(super) async fn with_owed_request<F: Future>(request: OwedRequest, future: F) -> F::Output {
    OWED_REQUEST.scope(request, future).await
}

pub(super) fn owed_request() -> Option<OwedRequest> {
    OWED_REQUEST.try_with(Clone::clone).ok()
}

#[derive(Clone)]
pub(super) struct LockedOutcome {
    pub origin: CommandRef,
    pub transition_key: String,
    pub state: i16,
    pub definition_matches: bool,
    pub origin_world_id: Option<String>,
    pub origin_reset_epoch: Option<String>,
}

pub(super) async fn lock(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    character: &[u8],
    request: &OwedRequest,
) -> StoredResult<Option<LockedOutcome>> {
    let row = sqlx::query("SELECT state,origin_world_id::text,origin_reset_epoch::text,definition_identity FROM game_quest_collect_outcome WHERE character_id=encode($1,'hex')::uuid AND game_session_id=encode($2,'hex')::uuid AND command_id=$3::text::numeric AND transition_key=$4 FOR UPDATE")
        .bind(character)
        .bind(request.origin.game_session_id().as_bytes().as_slice())
        .bind(request.origin.command_id().get().to_string())
        .bind(&request.transition_key)
        .fetch_optional(&mut **tx).await?;
    let Some(row) = row else { return Ok(None); };
    if row.try_get::<Vec<u8>, _>("definition_identity")? != request.definition_identity {
        return Ok(Some(LockedOutcome {
            origin: request.origin,
            transition_key: request.transition_key.clone(),
            state: 1,
            definition_matches: false,
            origin_world_id: row.try_get("origin_world_id")?,
            origin_reset_epoch: None,
        }));
    }
    Ok(Some(LockedOutcome {
        origin: request.origin,
        transition_key: request.transition_key.clone(),
        state: row.try_get("state")?,
        definition_matches: true,
        origin_world_id: row.try_get("origin_world_id")?,
        origin_reset_epoch: row.try_get("origin_reset_epoch")?,
    }))
}

pub(super) async fn mark_paid(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    character: &[u8],
    row: &LockedOutcome,
) -> StoredResult<bool> {
    Ok(sqlx::query("UPDATE game_quest_collect_outcome SET state=2,settled_at=now() WHERE character_id=encode($1,'hex')::uuid AND game_session_id=encode($2,'hex')::uuid AND command_id=$3::text::numeric AND transition_key=$4 AND state=1")
        .bind(character).bind(row.origin.game_session_id().as_bytes().as_slice())
        .bind(row.origin.command_id().get().to_string()).bind(&row.transition_key)
        .execute(&mut **tx).await?.rows_affected() == 1)
}

/// How the fenced settle transaction closes an owed row.
#[derive(Clone, Copy)]
pub(super) enum OwedSettle {
    Paid,
    Lapsed(&'static str),
}

impl DurabilityRoot {
    /// The one settle write outside a committed payout: lock the row, prove the current
    /// gameplay fence, then close a still-owed row. A stale fence returns its error and leaves
    /// the row owed. A lapse of a row decided under another Collect definition than
    /// `definition_identity` records `DEFINITION_CHANGED`.
    // One owed Collect settlement carries the fence, node proof, definition and gate together.
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn settle_owed_quest_collect(
        &self,
        authority: &super::ReconciledCharacterAuthority<'_, '_>,
        node: &super::NodeIncarnationProof,
        fence: super::CurrentCharacterGameplayFence,
        origin: CommandRef,
        transition_key: &str,
        definition_identity: Option<[u8; 32]>,
        to: OwedSettle,
    ) -> super::Result<()> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| super::CharacterProgressionError::AuthorityRejected)?;
        let node = node.clone();
        let transition_key = transition_key.to_owned();
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = super::begin_semantic_transaction(holder, deadline).await?;
                    super::assert_recovery_fence(&mut tx, &recovery).await?;
                    super::lock_admission_relations(&mut tx).await?;
                    let character = fence.character_id.as_bytes().as_slice();
                    let session = origin.game_session_id();
                    let command = origin.command_id().get().to_string();
                    let row = sqlx::query("SELECT state,definition_identity FROM game_quest_collect_outcome WHERE character_id=encode($1,'hex')::uuid AND game_session_id=encode($2,'hex')::uuid AND command_id=$3::text::numeric AND transition_key=$4 FOR UPDATE")
                        .bind(character)
                        .bind(session.as_bytes().as_slice())
                        .bind(&command)
                        .bind(&transition_key)
                        .fetch_optional(&mut *tx).await?;
                    let Some(row) = row else {
                        return Ok(Err(super::CharacterProgressionError::InvalidInput));
                    };
                    if let Err(error) = super::assert_gameplay_fence(&mut tx, &fence, &node).await? {
                        return Ok(Err(error));
                    }
                    if row.try_get::<i16, _>("state")? == 1 {
                        let (state, reason) = match to {
                            OwedSettle::Paid => (2_i16, None),
                            OwedSettle::Lapsed(reason) => {
                                let stored: Vec<u8> = row.try_get("definition_identity")?;
                                let changed = definition_identity
                                    .is_some_and(|current| stored.as_slice() != current.as_slice());
                                (3, Some(if changed { "DEFINITION_CHANGED" } else { reason }))
                            }
                        };
                        sqlx::query("UPDATE game_quest_collect_outcome SET state=$5,reason=$6,settled_at=now() WHERE character_id=encode($1,'hex')::uuid AND game_session_id=encode($2,'hex')::uuid AND command_id=$3::text::numeric AND transition_key=$4 AND state=1")
                            .bind(character)
                            .bind(session.as_bytes().as_slice())
                            .bind(&command)
                            .bind(&transition_key)
                            .bind(state)
                            .bind(reason)
                            .execute(&mut *tx).await?;
                    }
                    super::commit_semantic_transaction(tx, deadline).await?;
                    Ok(Ok(()))
                })
            })
            .await?
    }
}

pub async fn with_collect_probe<F: Future>(probe: Option<Arc<CollectProbe>>, future: F) -> F::Output {
    match probe {
        Some(probe) => COLLECT_PROBE.scope(probe, future).await,
        None => future.await,
    }
}

#[derive(Clone, Copy)]
#[repr(i16)]
enum CollectSource {
    LoopMove = 1,
    Transfer = 2,
    RewardMint = 3,
}

/// Receipt owners that can reconstruct a decision at the 3598 boundary.
#[derive(Clone, Copy)]
pub enum RecoverableCollectReceipt {
    LoopMove,
    Transfer,
    InboxWithdrawal([u8; 16]),
}

pub(in crate::durability) enum CollectReceipt {
    LoopMove(i16),
    Transfer,
    RewardMint,
    Recovered(RecoverableCollectReceipt),
}

/// A legacy decision whose immutable receipt has already been checked.
pub(in crate::durability) struct RecoveredCollect {
    source: CollectSource,
    probe: Arc<CollectProbe>,
}

impl RecoveredCollect {
    /// Read current custody and record the decision under the caller's writer fence.
    pub(in crate::durability) async fn record(
        self,
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        fence: &CurrentCharacterItemFence,
        command: CommandRef,
    ) -> StoredResult<()> {
        record_outcomes(tx, fence, command, self.source, &self.probe).await
    }
}

pub(in crate::durability) async fn prepare_recovered_collect(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    fence: &CurrentCharacterItemFence,
    command: CommandRef,
    receipt: RecoverableCollectReceipt,
) -> StoredResult<Option<RecoveredCollect>> {
    let Some(probe) = active_collect_probe() else {
        return Ok(None);
    };
    let source = eligible_source(tx, fence, command, CollectReceipt::Recovered(receipt)).await?;
    Ok(source.map(|source| RecoveredCollect { source, probe }))
}

async fn eligible_source(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    fence: &CurrentCharacterItemFence,
    command: CommandRef,
    receipt: CollectReceipt,
) -> StoredResult<Option<CollectSource>> {
    let operation = match receipt {
        CollectReceipt::LoopMove(operation) => Some(operation),
        CollectReceipt::Transfer => return Ok(Some(CollectSource::Transfer)),
        CollectReceipt::RewardMint => return Ok(Some(CollectSource::RewardMint)),
        CollectReceipt::Recovered(receipt) => {
            let session = command.game_session_id();
            let ordinal = command.command_id().get().to_string();
            let character = fence.character_id.as_bytes().as_slice();
            let mail = match receipt {
                RecoverableCollectReceipt::LoopMove => None,
                RecoverableCollectReceipt::InboxWithdrawal(item) => {
                    let Some(binding) = mail_receipt_binding(item) else {
                        return Ok(None);
                    };
                    Some(binding)
                }
                RecoverableCollectReceipt::Transfer => {
                    let legacy: bool = sqlx::query_scalar(
                        "SELECT EXISTS(SELECT 1 FROM game_item_transfer_receipts
                         WHERE game_session_id=encode($1,'hex')::uuid AND command_id=$2::text::numeric
                           AND character_id=encode($3,'hex')::uuid AND pre_collect_outcome)",
                    )
                    .bind(session.as_bytes().as_slice())
                    .bind(ordinal)
                    .bind(character)
                    .fetch_one(&mut **tx)
                    .await?;
                    return Ok(legacy.then_some(CollectSource::Transfer));
                }
            };
            // Ordinary MOVE replay can have lost its Inbox handle. Reuse the
            // terminal owner's mail discriminator, and bind the exact item when
            // pending receipt recovery retained it.
            let row: Option<(i16, bool)> = sqlx::query_as(
                "SELECT r.operation,r.pre_collect_outcome FROM game_item_loop_move_receipts r
                 WHERE r.game_session_id=encode($1,'hex')::uuid AND r.command_id=$2::text::numeric
                   AND r.character_id=encode($3,'hex')::uuid
                   AND ((r.quick_loot_ordinal=0 AND $4::bytea IS NULL)
                     OR (r.quick_loot_ordinal=1 AND EXISTS(
                       SELECT 1 FROM game_depot_search_retrieve_receipts p
                       WHERE p.game_session_id=r.game_session_id AND p.command_id=r.command_id
                         AND p.character_id=r.character_id AND p.created_xact_id=r.created_xact_id
                         AND p.found AND p.retrieved>0
                         AND CASE WHEN octet_length(p.request)=16 THEN get_byte(p.request,6)<16 ELSE FALSE END
                         AND ($4 IS NULL OR p.request=$4))))
                 ORDER BY r.quick_loot_ordinal LIMIT 1",
            )
            .bind(session.as_bytes().as_slice())
            .bind(ordinal)
            .bind(character)
            .bind(mail.as_ref().map(|binding| binding.as_slice()))
            .fetch_optional(&mut **tx)
            .await?;
            row.and_then(|(operation, legacy)| legacy.then_some(operation))
        }
    };
    Ok(operation.filter(|kind| *kind != OPERATION_DROP).map(|_| CollectSource::LoopMove))
}

pub(in crate::durability) async fn decide(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    fence: &CurrentCharacterItemFence,
    command: CommandRef,
    receipt: CollectReceipt,
) -> StoredResult<()> {
    let Some(probe) = active_collect_probe() else {
        return Ok(());
    };
    let Some(source) = eligible_source(tx, fence, command, receipt).await? else {
        return Ok(());
    };
    record_outcomes(tx, fence, command, source, &probe).await
}

async fn record_outcomes(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    fence: &CurrentCharacterItemFence,
    command: CommandRef,
    source: CollectSource,
    probe: &CollectProbe,
) -> StoredResult<()> {
    let character = fence.character_id.as_bytes().as_slice();
    let track_keys: Vec<_> = probe
        .stages
        .iter()
        .flat_map(|stage| stage.guards.iter().map(|guard| guard.key.as_str()))
        .collect();
    let track_rows = sqlx::query(
        "SELECT track_key,value FROM game_character_quest_tracks WHERE character_id=encode($1,'hex')::uuid AND track_key=ANY($2::text[])",
    )
    .bind(character)
    .bind(track_keys)
    .fetch_all(&mut **tx)
    .await?;
    let Some(level): Option<i64> = sqlx::query_scalar(
        "SELECT level FROM game_character_progression_state WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(character)
    .fetch_optional(&mut **tx)
    .await?
    else {
        // Progression rows are not an item-custody admission requirement.  An
        // admitted legacy Character simply has no applicable Collect stage.
        return Ok(());
    };
    let world = fence.runtime_scope.world_id();
    let reset_epoch: Option<String> = sqlx::query_scalar(
        "SELECT reset_epoch::text FROM game_world_reset_active WHERE world_id=encode($1,'hex')::uuid",
    )
    .bind(world.as_bytes().as_slice())
    .fetch_optional(&mut **tx)
    .await?;
    for stage in &probe.stages {
        let guards_hold = stage.guards.iter().all(|guard| {
            let value = track_rows
                .iter()
                .find(|row| row.try_get::<&str, _>("track_key").ok() == Some(guard.key.as_str()))
                .and_then(|row| row.try_get::<i64, _>("value").ok())
                .unwrap_or(guard.initial);
            (guard.minimum..=guard.maximum).contains(&value)
        });
        if !guards_hold
            || level < i64::from(stage.minimum_level)
            || !authored_admission::prerequisites_hold_keys(tx, character, &stage.prerequisites).await?
        {
            continue;
        }
        let rows = collection::carried(tx, character, world, &stage.collection).await?;
        if !collection::satisfies(&stage.collection, &rows)? {
            continue;
        }
        let identity = stage
            .collection
            .definition_identity()
            .map_err(|_| crate::durability::DurabilityError::InvalidStoredState)?;
        sqlx::query(
            "INSERT INTO game_quest_collect_outcome(character_id,game_session_id,command_id,transition_key,source,definition_identity,origin_world_id,origin_reset_epoch) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3::text::numeric,$4,$5,$6,encode($7,'hex')::uuid,$8::text::numeric) ON CONFLICT DO NOTHING",
        )
        .bind(character)
        .bind(command.game_session_id().as_bytes().as_slice())
        .bind(command.command_id().get().to_string())
        .bind(&stage.collection.key)
        .bind(source as i16)
        .bind(identity.as_slice())
        .bind(world.as_bytes().as_slice())
        .bind(reset_epoch.as_deref())
        .execute(&mut **tx)
        .await?;
    }
    Ok(())
}
