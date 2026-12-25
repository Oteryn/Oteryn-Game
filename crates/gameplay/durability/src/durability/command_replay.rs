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
}

#[derive(Clone, PartialEq, Eq)]
pub enum CommittedCommandReply {
    Market(oteryn_protocol_oteryn::market::MarketReply),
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
                | quick_loot::COMMAND_TYPE_QUICK_LOOT_V2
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
        self.replay_receipt(key, fence, false).await
    }

    /// [`Self::replay_or_fence`] for an Item USE whose original attempt may still be committing:
    /// it waits for the session's writers first, so a miss proves the command did not commit.
    pub async fn replay_settled_use(
        &self,
        key: ReceiptKey<'_>,
        fence: CurrentCharacterItemFence,
    ) -> Result<Option<CommandReceipt>, DurabilityError> {
        if key.command_type != world_object::COMMAND_TYPE_USE_INTENT {
            return Err(DurabilityError::InvalidStoredState);
        }
        self.replay_receipt(key, fence, true).await
    }

    async fn replay_receipt(
        &self,
        key: ReceiptKey<'_>,
        fence: CurrentCharacterItemFence,
        settled: bool,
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
        self.issue_semantic_pass_in_turn().await?.run(move |holder, deadline| Box::pin(async move {
            let mut tx = begin_semantic_transaction(holder, deadline).await?;
            if settled {
                super::db::lock_session_writers(&mut tx, fence.game_session_id).await?;
            }
            if matches!(command_type, quick_loot::COMMAND_TYPE_QUICK_LOOT | quick_loot::COMMAND_TYPE_QUICK_LOOT_V2) {
                let receipt = super::item_loop_move::read_quick_loot_receipt(
                    &mut tx, command, fence, &payload, command_type,
                ).await?;
                finish_receipt_read(tx, deadline).await?;
                return Ok(receipt.map(|result| match result {
                    Ok(payload) => CommandReceipt::Payload(payload),
                    Err(_) => CommandReceipt::Stale,
                }));
            }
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

#[cfg(test)]
mod tests {
    /// A receipt read that recovery answers "rejected" for must wait for the original writer
    /// after its recovery fence and before it reads the receipt.
    #[test]
    fn recovery_receipt_reads_wait_for_the_writer_before_they_report_a_miss() {
        let reads = [
            (
                include_str!("house_hireling/food.rs"),
                "read_hireling_food_receipt",
                "SELECT",
            ),
            (
                include_str!("npc_trade/hireling.rs"),
                "read_hireling_package_receipt",
                "SELECT",
            ),
            (
                include_str!("item_use/mining.rs"),
                "read_pick_refining_receipt",
                "SELECT",
            ),
            (
                include_str!("item_use/drome_cube.rs"),
                "read_drome_cube_receipt",
                "SELECT",
            ),
            (
                include_str!("item_use/concoction/kooldown_aid.rs"),
                "find_kooldown_aid_receipt",
                "read_receipt(",
            ),
            (
                include_str!("item_quick_loot.rs"),
                "read_quick_loot_command_receipt",
                "read_quick_loot_receipt(",
            ),
            (
                include_str!("item_imbuement.rs"),
                "read_imbuement_command",
                "replay(",
            ),
            (
                include_str!("item_timed_runtime.rs"),
                "read_timed_command",
                "receipt(",
            ),
        ];
        for (source, name, receipt) in reads {
            let body = source
                .split_once(&format!("async fn {name}("))
                .map(|(_, body)| body)
                .unwrap_or_default();
            let fence = body.find("assert_recovery_fence(");
            let after = &body[fence.unwrap_or_default()..];
            let wait = after
                .find("lock_session_writers(")
                .or_else(|| after.find("lock_loop_command("));
            let read = after.find(receipt);
            assert!(fence.is_some() && wait.is_some() && wait < read, "{name}");
        }
    }
}
