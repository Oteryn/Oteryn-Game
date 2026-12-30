//! Depot transfers share the item-loop transaction, replay and conservation owner.
use super::*;
use crate::domain::premium::PremiumGate;
use oteryn_gameplay_items::depot::{DEPOT_BOXES, DEPOT_FREE_ENTRIES, DEPOT_HARD_ENTRIES};
use oteryn_gameplay_items::quick_loot::Recipient;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct DepotMove {
    pub town: u16,
    pub box_number: u8,
    pub deposit: bool,
    /// Canonical wire request digest, so replay needs no ephemeral handle resolution.
    pub request_digest: [u8; 32],
    /// Current native entitlement decision. Never reconstructed from a receipt or client tier.
    #[serde(skip)]
    pub premium: PremiumGate,
}

pub(super) async fn plan_deposit(
    tx: &mut Transaction<'_, Postgres>,
    character: CharacterId,
    access: DepotMove,
    height: i32,
    quantity: u32,
    facts: &ItemDefinitionFacts,
) -> LoopResult<PlannedDestination> {
    if !(1..=DEPOT_BOXES).contains(&access.box_number) || height != 0 {
        return refuse(LoopMoveRefusal::NotSupported);
    }
    let (maximum, _) = stack_maximum(facts.stack)
        .map_err(|_| LoopError::Refused(LoopMoveRefusal::NotSupported))?;
    if quantity > maximum {
        return Err(DurabilityError::InvalidStoredState.into());
    }
    // The item fence holds the Character root lock. Town selects custody, while
    // the deposit limit counts the Character's entries across all towns.
    let count: i64 = sqlx::query_scalar(
        "SELECT COALESCE(sum(committed),0)::bigint FROM game_character_depot_box_counters \
         WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(character.as_bytes().as_slice())
    .fetch_one(&mut **tx)
    .await?;
    let limit = if access.premium.premium_current() {
        DEPOT_HARD_ENTRIES
    } else {
        DEPOT_FREE_ENTRIES
    };
    if count >= i64::from(limit) {
        return refuse(LoopMoveRefusal::NoRoom);
    }
    Ok(PlannedDestination {
        target: Target::Depot {
            town: access.town,
            box_number: access.box_number,
        },
        receiver: None,
        rest: quantity,
    })
}

pub(super) async fn place(
    tx: &mut Transaction<'_, Postgres>,
    item: [u8; 16],
    world: [u8; 16],
    character: CharacterId,
    town: u16,
    box_number: u8,
) -> LoopResult<()> {
    sqlx::query(
        "INSERT INTO game_item_character_depot_locations \
        (item_instance_id,world_id,character_id,town_id,box_number) \
        VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,$4,$5)",
    )
    .bind(item.as_slice())
    .bind(world.as_slice())
    .bind(character.as_bytes().as_slice())
    .bind(i32::from(town))
    .bind(i16::from(box_number))
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// The container that Obtain assigns to `definition`. The caller checks Premium.
/// `None`: the main backpack takes it.
pub(super) async fn obtain_destination<C: ItemLoopContent>(
    tx: &mut Transaction<'_, Postgres>,
    character: CharacterId,
    world: [u8; 16],
    content: &C,
    definition: &TypedDefinitionRef,
) -> LoopResult<Option<LoopDestination>> {
    let targets = super::super::character_quick_loot::load_obtain(tx, character.as_bytes()).await?;
    let category = preferred_category(content, definition, |category| {
        targets.contains_key(&Some(category))
    });
    let target = targets.get(&Some(category)).or_else(|| targets.get(&None));
    let Some(target @ Recipient::Container(_)) = target.copied() else {
        return Ok(None);
    };
    match quick_loot::recipient(tx, character, world, content, target).await {
        Ok(destination) => Ok(Some(destination)),
        // The container is gone or no longer carried.
        Err(LoopError::Refused(_)) => Ok(None),
        Err(error) => Err(error),
    }
}

impl DurabilityRoot {
    /// Depot-only replay with exact intent binding, before resolving a session handle.
    pub async fn read_depot_move_replay(
        &self,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        character: CharacterId,
        command: CommandRef,
        access: DepotMove,
    ) -> Result<LoopMoveReplay, DurabilityError> {
        let record = recovery
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        self.issue_semantic_pass_in_turn().await?.run(move |holder,deadline| Box::pin(async move {
            let mut tx=super::super::db::begin_semantic_transaction(holder,deadline).await?;
            assert_recovery_fence(&mut tx,&record).await?;
            lock_loop_command(&mut tx,command).await?;
            let row=sqlx::query("SELECT character_id::text,intent FROM game_item_loop_move_receipts WHERE game_session_id=encode($1,'hex')::uuid AND command_id=$2::text::numeric(20,0)")
                .bind(command.game_session_id().as_bytes().as_slice()).bind(command.command_id().get().to_string()).fetch_optional(&mut *tx).await?;
            let replay=if let Some(row)=row {
                let intent:Vec<u8>=row.try_get("intent")?;
                let intent:serde_json::Value=serde_json::from_slice(&intent).map_err(|_|DurabilityError::InvalidStoredState)?;
                if uuid_text(row.try_get("character_id")?)? == *character.as_bytes()
                    && intent.get("depot")==Some(&serde_json::to_value(access).map_err(|_|DurabilityError::InvalidStoredState)?) {
                    LoopMoveReplay::Moved
                } else { LoopMoveReplay::Conflicting }
            } else { LoopMoveReplay::Absent };
            super::super::db::commit_semantic_read(tx,deadline).await?;
            Ok(replay)
        })).await
    }

    /// Whole empty-item/stack transfer, under the same current fence and receipt as item moves.
    #[allow(clippy::too_many_arguments)]
    pub async fn commit_depot_move<C: ItemLoopContent>(
        &self,
        permit: &SpellLanePermit,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: &CurrentCharacterItemFence,
        command: CommandRef,
        content: &C,
        access: DepotMove,
        item: [u8; 16],
    ) -> std::result::Result<std::result::Result<LoopMoveReceipt, LoopMoveRefusal>, DurabilityError>
    {
        self.commit_depot_move_at(
            permit, recovery, node, fence, command, content, access, item, None,
        )
        .await
    }

    /// CONTAINER-MANUAL-SORT-1 (capability 510): a deposit with a `slot` places its entry at
    /// that slot of the box's view order in the same transaction
    /// (`container_sort::place_at_depot_slot`). A withdrawal ignores the slot.
    #[allow(clippy::too_many_arguments)]
    pub async fn commit_depot_move_at<C: ItemLoopContent>(
        &self,
        permit: &SpellLanePermit,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: &CurrentCharacterItemFence,
        command: CommandRef,
        content: &C,
        access: DepotMove,
        item: [u8; 16],
        slot: Option<u32>,
    ) -> std::result::Result<std::result::Result<LoopMoveReceipt, LoopMoveRefusal>, DurabilityError>
    {
        if !(1..=DEPOT_BOXES).contains(&access.box_number) {
            return Ok(Err(LoopMoveRefusal::Rejected));
        }
        self.commit_loop_with_depot(
            Some(permit),
            recovery,
            node,
            fence,
            command,
            content,
            LoopMoveRequest {
                item,
                count: None,
                pickup_cell: None,
                destination: LoopDestination::MainBackpack,
            },
            Some(access),
            None,
            slot.filter(|_| access.deposit),
            &[],
            None,
            None,
        )
        .await
    }
}
