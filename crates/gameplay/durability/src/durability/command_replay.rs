//! Immutable command replay at the route boundary, before live custody is consulted.
use super::{
    DurabilityError, DurabilityRoot,
    character_forge_dust::ForgeReply,
    consume_transform::ConsumeTransformResult,
    db::{begin_semantic_transaction, commit_semantic_read},
    item_transfer::CurrentCharacterItemFence,
};
use crate::foundation::{CommandRef, RuntimeScopeRefV1};
use oteryn_gameplay_progression::condition_potions::PotionCondition;
use oteryn_protocol_oteryn::{
    house_rotation, item_forge, item_rotate, quick_loot, stash, world_object,
};
use sqlx::Row;

#[derive(Clone, Copy)]
pub struct ReceiptKey<'a> {
    pub command: CommandRef,
    pub command_type: u32,
    pub payload: &'a [u8],
}

pub enum CommandReceipt {
    Stale,
    Committed,
    KooldownAid,
    HouseItem(ConsumeTransformResult),
    ConditionPotion(PotionCondition),
    Payload(Vec<u8>),
    Stash(super::character_stash::StashReceipt),
    DepotStash(stash::StashOutcome, u32),
    Forge(Result<ForgeReply, item_forge::RefusalReason>),
}

/// Issuing identity retained by the Channel for an unresolved command.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct CommittedCommandKey {
    pub command: CommandRef,
    pub fence: CurrentCharacterItemFence,
    pub family: CommittedCommandFamily,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum CommittedCommandFamily {
    Market(super::market::MarketReceiptKey),
    TeamFinderLeader,
    TeamFinderMember,
    WorldEvent,
}

#[derive(Clone, PartialEq, Eq)]
pub enum CommittedCommandReply {
    Market(oteryn_protocol_oteryn::market::MarketReply),
    TeamFinder(bool),
    WorldEvent(Vec<u8>),
}

#[derive(Clone, PartialEq, Eq)]
pub struct CommittedCommandProof {
    pub key: CommittedCommandKey,
    pub reply: CommittedCommandReply,
}

impl CommittedCommandKey {
    pub(super) async fn read_locked(
        self,
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    ) -> Result<Option<CommittedCommandReply>, DurabilityError> {
        if self.command.game_session_id() != self.fence.game_session_id {
            return Ok(None);
        }
        match self.family {
            CommittedCommandFamily::Market(key) => key
                .read_resume_success_locked(tx, self.command, self.fence)
                .await
                .map(|reply| reply.map(CommittedCommandReply::Market)),
            family => {
                let sql = match family {
                    CommittedCommandFamily::TeamFinderLeader =>
                        "SELECT accepted, ''::bytea FROM game_team_finder_leader_receipts
                         WHERE game_session_id=$1 AND command_id=$2::text::numeric AND leader_character_id=$3",
                    CommittedCommandFamily::TeamFinderMember =>
                        "SELECT accepted, ''::bytea FROM game_team_finder_member_receipts
                         WHERE game_session_id=$1 AND command_id=$2::text::numeric AND character_id=$3",
                    CommittedCommandFamily::WorldEvent =>
                        "SELECT true, result FROM game_world_event_query_receipts
                         WHERE game_session_id=$1 AND command_id=$2::text::numeric AND character_id=$3 AND world_id=$4",
                    CommittedCommandFamily::Market(_) => return Err(DurabilityError::InvalidStoredState),
                };
                let query = sqlx::query_as::<_, (bool, Vec<u8>)>(sql)
                    .bind(sqlx::types::Uuid::from_bytes(
                        *self.fence.game_session_id.as_bytes(),
                    ))
                    .bind(self.command.command_id().get().to_string())
                    .bind(sqlx::types::Uuid::from_bytes(
                        *self.fence.character_id.as_bytes(),
                    ));
                let row = if family == CommittedCommandFamily::WorldEvent {
                    query
                        .bind(sqlx::types::Uuid::from_bytes(
                            *self.fence.runtime_scope.world_id().as_bytes(),
                        ))
                        .fetch_optional(&mut **tx)
                        .await?
                } else {
                    query.fetch_optional(&mut **tx).await?
                };
                row.map(|(accepted, payload)| {
                    if family == CommittedCommandFamily::WorldEvent {
                        oteryn_protocol_oteryn::world_event::decode_world_event_state(&payload)
                            .map_err(|_| DurabilityError::InvalidStoredState)?;
                        Ok(CommittedCommandReply::WorldEvent(payload))
                    } else {
                        Ok(CommittedCommandReply::TeamFinder(accepted))
                    }
                })
                .transpose()
            }
        }
    }
}

impl ReceiptKey<'_> {
    pub fn covers(command_type: u32) -> bool {
        matches!(
            command_type,
            world_object::COMMAND_TYPE_USE_INTENT
                | house_rotation::COMMAND
                | item_rotate::COMMAND_TYPE_ITEM_ROTATE
                | quick_loot::COMMAND_TYPE_QUICK_LOOT
                | quick_loot::COMMAND_TYPE_QUICK_LOOT_DESTINATIONS
                | quick_loot::COMMAND_TYPE_QUICK_LOOT_DISTRIBUTE
                | stash::COMMAND_TYPE_STASH_ROW_ACTION
                | stash::COMMAND_TYPE_STASH_INTENT
                | item_forge::COMMAND_TYPE_ITEM_FORGE
        )
    }
}

// Stable encoding of the original world, scope and generations.
pub(super) fn encode_receipt_fence(fence: CurrentCharacterItemFence) -> Vec<u8> {
    let mut binding = Vec::with_capacity(57);
    binding.extend_from_slice(fence.runtime_scope.world_id().as_bytes());
    match fence.runtime_scope {
        RuntimeScopeRefV1::Channel { channel_id, .. } => {
            binding.push(1);
            binding.extend_from_slice(channel_id.as_bytes());
        }
        RuntimeScopeRefV1::Instance { instance_id, .. } => {
            binding.push(2);
            binding.extend_from_slice(&instance_id);
        }
    }
    binding.extend_from_slice(&fence.connection_generation.get().to_le_bytes());
    binding.extend_from_slice(&fence.character_lease_generation.to_le_bytes());
    binding.extend_from_slice(&fence.scope_ownership_generation.get().to_le_bytes());
    binding
}

pub(super) fn receipt_read_error<E>(_: E) -> DurabilityError {
    DurabilityError::Unavailable
}

// A read-only transaction cannot leave an uncertain write.
pub(super) async fn finish_receipt_read(
    tx: sqlx::Transaction<'_, sqlx::Postgres>,
    deadline: tokio::time::Instant,
) -> Result<(), DurabilityError> {
    commit_semantic_read(tx, deadline)
        .await
        .map_err(receipt_read_error)
}

impl DurabilityRoot {
    /// A miss grants no authority. Callers continue through their existing writer fences.
    /// Errors describe only this read; the command has not entered a writer.
    pub async fn replay_or_fence(
        &self,
        key: ReceiptKey<'_>,
        fence: CurrentCharacterItemFence,
    ) -> Result<Option<CommandReceipt>, DurabilityError> {
        if key.command_type == item_forge::COMMAND_TYPE_ITEM_FORGE {
            if key.command.game_session_id() != fence.game_session_id {
                return Ok(Some(CommandReceipt::Stale));
            }
            if key.payload.len() != item_forge::REQUEST_BYTES {
                return Ok(Some(CommandReceipt::Forge(Err(
                    item_forge::RefusalReason::InvalidRequest,
                ))));
            }
            return Box::pin(self.replay_forge_command(key, fence)).await;
        }
        if key.command.game_session_id() != fence.game_session_id
            || key.payload.len() > world_object::MAX_USE_INTENT_BYTES
        {
            return Ok(None);
        }
        if !ReceiptKey::covers(key.command_type) {
            return Ok(None);
        }
        if key.command_type == stash::COMMAND_TYPE_STASH_INTENT {
            return self.probe_stash_receipt(key, fence).await;
        }
        let command = key.command;
        let payload = key.payload.to_vec();
        let command_type = key.command_type;
        let (channel, instance) = match fence.runtime_scope {
            RuntimeScopeRefV1::Channel { channel_id, .. } => (Some(*channel_id.as_bytes()), None),
            RuntimeScopeRefV1::Instance { instance_id, .. } => (None, Some(instance_id)),
        };
        self.try_issue_semantic_pass()?.run(move |holder, deadline| Box::pin(async move {
            let mut tx = begin_semantic_transaction(holder, deadline).await?;
            let rows = sqlx::query(
                "SELECT * FROM game_item_route_receipt(encode($1,'hex')::uuid,$2::text::numeric,
                 encode($3,'hex')::uuid,encode($4,'hex')::uuid,encode($5,'hex')::uuid,encode($6,'hex')::uuid,
                 $7::text::numeric,$8::text::numeric,$9::text::numeric,$10,$11,$12)
                 UNION ALL
                 SELECT kind,NULL::bytea,NULL::jsonb,NULL::text FROM game_consumable_route_receipt(
                  encode($1,'hex')::uuid,$2::text::numeric,encode($3,'hex')::uuid,$10,$11,$12)",
            )
            .bind(fence.game_session_id.as_bytes().as_slice())
            .bind(command.command_id().get().to_string())
            .bind(fence.character_id.as_bytes().as_slice())
            .bind(fence.runtime_scope.world_id().as_bytes().as_slice())
            .bind(channel.as_ref().map(<[u8; 16]>::as_slice))
            .bind(instance.as_ref().map(<[u8; 16]>::as_slice))
            .bind(fence.connection_generation.get().to_string())
            .bind(fence.character_lease_generation.to_string())
            .bind(fence.scope_ownership_generation.get().to_string())
            .bind(encode_receipt_fence(fence))
            .bind(i64::from(command_type)).bind(payload)
            .fetch_all(&mut *tx).await?;
            let receipt = match rows.as_slice() {
                [] => None,
                [row] => Some(match row.try_get::<&str, _>("kind")? {
                    "stale" => CommandReceipt::Stale,
                    "use" => CommandReceipt::Committed,
                    "kooldown_aid" => CommandReceipt::KooldownAid,
                    "house" => CommandReceipt::HouseItem(ConsumeTransformResult {
                        disposition: world_object::UseDisposition::Committed,
                        fresh: false,
                        recipe: Some(row.try_get("recipe")?),
                        effects: row.try_get("effects")?,
                    }),
                    "potion" => CommandReceipt::ConditionPotion(
                        PotionCondition::from_key(row.try_get::<&str, _>("recipe")?)
                            .ok_or(DurabilityError::InvalidStoredState)?,
                    ),
                    "payload" => CommandReceipt::Payload(row.try_get("payload")?),
                    _ => return Err(DurabilityError::InvalidStoredState),
                }),
                _ => return Err(DurabilityError::InvalidStoredState),
            };
            finish_receipt_read(tx, deadline).await?;
            Ok(receipt)
        })).await.map_err(receipt_read_error)
    }
}
