//! One drag that leaves or reaches the floor of a named House. The House interior writer owns
//! floor custody; this module finds the item, applies the drag rules and names the refusal.
use super::*;
use oteryn_gameplay_domain::domain::item_definition::ItemStackClass;
use crate::durability::house_interior::{
    HouseBackpackFacts, HouseCharacterSource, HouseInteriorLoadError, HouseInteriorLoadedItem,
    HouseItemAction, HouseItemRequest, HouseWriterError, ViewSlot, cause_lock, hex,
    load_house_interior_in_transaction,
};

const SIM_REVISION: &str = "sim-1";

#[derive(Clone, Copy, Debug)]
pub enum HouseFloorTarget {
    MainBackpack,
    /// Only the main backpack itself; the interior writer reaches no nested container.
    Container([u8; 16]),
    Tile {
        /// House coordinates, as [`HouseActionContext::position`].
        position: [i32; 3],
        /// How many stored items the tile may already hold.
        stored_max: usize,
        /// Somebody stands there, so nothing that blocks a step may be put down.
        occupied: bool,
    },
}

#[derive(Clone, Copy, Debug)]
pub struct HouseFloorMove<'a> {
    pub item: [u8; 16],
    pub count: Option<u32>,
    pub target: HouseFloorTarget,
    pub binding: Option<HouseMoveBinding<'a>>,
    pub equipped_slot: Option<u8>,
    /// The place in the backpack's view order that a picked up item takes (capability 510).
    pub slot: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HouseFloorOutcome {
    Moved,
    /// Neither the item nor its target is on the floor of this House; nothing was written.
    NotOnFloor,
    TooFar,
    Refused(LoopMoveRefusal),
}

/// The part of a stored floor move that tells a repeated command from a different one.
pub(super) struct StoredFloorMove {
    pub wire: Option<String>,
    item: [u8; 16],
    position: Option<String>,
}

struct Request {
    context: HouseActionContext,
    item: [u8; 16],
    count: Option<u32>,
    target: HouseFloorTarget,
    wire: Option<Vec<u8>>,
    source_parent: Option<[u8; 16]>,
    equipped_slot: Option<u8>,
}

impl Request {
    fn repeats(&self, stored: &StoredFloorMove) -> bool {
        let position = match self.target {
            HouseFloorTarget::Tile { position, .. } => Some(hex(&spatial_position(position))),
            HouseFloorTarget::MainBackpack | HouseFloorTarget::Container(_) => None,
        };
        stored.wire == self.wire.as_deref().map(hex)
            && stored.item == self.item
            && stored.position == position
    }
}

enum Plan {
    Done(HouseFloorOutcome),
    Write {
        request: Box<HouseItemRequest>,
        bound: bool,
    },
}

fn spatial_position(position: [i32; 3]) -> Vec<u8> {
    position.map(i32::to_be_bytes).concat()
}

/// Whether `command` already moved an item to, from or over the floor. The cause lock waits for
/// an attempt in flight, so `Absent` proves that none committed.
pub(super) async fn replay(
    tx: &mut Transaction<'_, Postgres>,
    context: &HouseActionContext,
    command: CommandRef,
    repeats: impl Fn(&StoredFloorMove) -> bool + Send,
) -> LoopResult<LoopMoveReplay> {
    cause_lock(tx, command).await?;
    let row = sqlx::query(
        "SELECT r.character_id::text AS character_id, v.world_id::text AS world_id, v.house_key, \
                v.house_scope_generation::text AS scope_generation, \
                v.source_item_instance_id::text AS item, v.house_intent->>'wire' AS wire, \
                v.house_intent->>'destination_position' AS position \
           FROM game_item_transfer_receipts r \
           JOIN game_item_transfer_reservations v \
             ON v.game_session_id = r.game_session_id AND v.command_id = r.command_id \
          WHERE r.game_session_id = encode($1,'hex')::uuid AND r.command_id = $2::text::numeric \
            AND r.shape BETWEEN 5 AND 7",
    )
    .bind(command.game_session_id().as_bytes().as_slice())
    .bind(command.command_id().get().to_string())
    .fetch_optional(&mut **tx)
    .await?;
    let Some(row) = row else {
        return Ok(LoopMoveReplay::Absent);
    };
    let fence = context.fence();
    let stored = StoredFloorMove {
        wire: row.try_get("wire")?,
        item: uuid_text(row.try_get("item")?)?,
        position: row.try_get("position")?,
    };
    let same = uuid_text(row.try_get("character_id")?)? == *fence.character_id.as_bytes()
        && uuid_text(row.try_get("world_id")?)? == *context.house().world_id().as_bytes()
        && row.try_get::<Option<String>, _>("house_key")?.as_deref()
            == Some(context.house().house_key())
        && row
            .try_get::<Option<String>, _>("scope_generation")?
            .as_deref()
            == Some(fence.scope_ownership_generation.get().to_string().as_str())
        && repeats(&stored);
    Ok(if same {
        LoopMoveReplay::Moved
    } else {
        LoopMoveReplay::Conflicting
    })
}

fn load_error(error: HouseInteriorLoadError) -> LoopError {
    match error {
        HouseInteriorLoadError::NotCurrent => LoopError::Refused(LoopMoveRefusal::Stale),
        HouseInteriorLoadError::StorageFull => LoopError::Refused(LoopMoveRefusal::NoRoom),
        HouseInteriorLoadError::InvalidInput | HouseInteriorLoadError::InvalidStoredState => {
            LoopError::Durability(DurabilityError::InvalidStoredState)
        }
        HouseInteriorLoadError::Durability(error) => LoopError::Durability(error),
    }
}

/// Where the Character carries the item. The writer proves the location again.
async fn carried_source(
    tx: &mut Transaction<'_, Postgres>,
    request: &Request,
) -> LoopResult<HouseCharacterSource> {
    if let Some(slot) = request.equipped_slot {
        return Ok(HouseCharacterSource::Equipment { slot });
    }
    let character = request.context.fence().character_id;
    let entry = sqlx::query(
        "SELECT parent_item_instance_id::text AS parent, placement_ordinal::text AS ordinal \
           FROM game_item_container_entries \
          WHERE item_instance_id = encode($1,'hex')::uuid AND character_id = encode($2,'hex')::uuid",
    )
    .bind(request.item.as_slice())
    .bind(character.as_bytes().as_slice())
    .fetch_optional(&mut **tx)
    .await?;
    let Some(entry) = entry else {
        // The writer takes direct backpack entries and worn items only.
        let elsewhere: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM game_item_nested_entries WHERE item_instance_id = encode($1,'hex')::uuid) \
                 OR EXISTS(SELECT 1 FROM game_item_container_slots WHERE item_instance_id = encode($1,'hex')::uuid)",
        )
        .bind(request.item.as_slice())
        .fetch_one(&mut **tx)
        .await?;
        return refuse(if elsewhere {
            LoopMoveRefusal::NotSupported
        } else {
            LoopMoveRefusal::Stale
        });
    };
    let parent = uuid_text(entry.try_get("parent")?)?;
    if request
        .source_parent
        .is_some_and(|expected| expected != parent)
    {
        return refuse(LoopMoveRefusal::Stale);
    }
    let ordinal = entry
        .try_get::<String, _>("ordinal")?
        .parse::<u64>()
        .map_err(|_| DurabilityError::InvalidStoredState)?;
    Ok(HouseCharacterSource::Inventory { parent, ordinal })
}

/// The main backpack with room, tree size and capacity for the whole stack.
async fn backpack_for<C: ItemLoopContent>(
    tx: &mut Transaction<'_, Postgres>,
    content: &C,
    request: &Request,
    definition: &TypedDefinitionRef,
    quantity: u32,
) -> LoopResult<HouseBackpackFacts> {
    let character = request.context.fence().character_id;
    let world = *request.context.house().world_id().as_bytes();
    let Some(backpack) = load_slot(tx, character).await? else {
        return refuse(LoopMoveRefusal::NoBackpack);
    };
    if let HouseFloorTarget::Container(container) = request.target
        && container != backpack.item_instance_id
    {
        return refuse(LoopMoveRefusal::NotSupported);
    }
    let Some(capacity) = content
        .loop_facts(&backpack.definition)
        .and_then(|facts| facts.container_capacity)
        .filter(|capacity| *capacity > 0)
    else {
        return refuse(LoopMoveRefusal::NoBackpack);
    };
    let tree: i64 = sqlx::query_scalar("SELECT game_item_loop_tree_size(encode($1,'hex')::uuid)")
        .bind(character.as_bytes().as_slice())
        .fetch_one(&mut **tx)
        .await?;
    if tree >= ITEM_LOOP_TREE_ITEMS_MAX {
        return refuse(LoopMoveRefusal::NoRoom);
    }
    let unit = match content.weight_of(definition) {
        Ok(unit) => unit,
        Err(ItemWeightRefused::Unknown) => return refuse(LoopMoveRefusal::WeightUnknown),
        Err(ItemWeightRefused::DefinitionMismatch) => return refuse(LoopMoveRefusal::Rejected),
    };
    let carried = carried_weight(tx, character, world, content).await?;
    let available = read_derived_transfer_capacity_centi_oz(tx, character, content).await?;
    let item = InventoryItem {
        item_instance_id: request.item,
        definition: definition.clone(),
        quantity,
    };
    match plan_capacity(CapacityMove::IntoCharacter {
        carried_weight: Some(carried),
        capacity: Some(available),
        incoming: &[IncomingWeight {
            item: &item,
            weight_definition: definition,
            unit_weight: Some(unit),
        }],
    }) {
        Ok(_) => {}
        Err(CapacityRefusal::Overweight { .. }) => return refuse(LoopMoveRefusal::Overweight),
        Err(_) => return Err(DurabilityError::InvalidStoredState.into()),
    }
    Ok(HouseBackpackFacts {
        definition: backpack.definition,
        capacity: capacity.min(GAMEITEM01_CONTAINER_ENTRIES_MAX),
    })
}

/// The writer's request from one locked view of this House; it proves every fact again.
async fn plan<C: ItemLoopContent>(
    tx: &mut Transaction<'_, Postgres>,
    node: &NodeIncarnationProof,
    command: CommandRef,
    content: &C,
    request: &Request,
) -> LoopResult<Plan> {
    let context = &request.context;
    if !custody_current(tx, node, context).await? {
        return refuse(LoopMoveRefusal::Rejected);
    }
    // A repeated command answers from its receipt, whatever moved or was revoked since.
    match replay(tx, context, command, |stored| request.repeats(stored)).await? {
        LoopMoveReplay::Absent => {}
        LoopMoveReplay::Moved => return Ok(Plan::Done(HouseFloorOutcome::Moved)),
        LoopMoveReplay::Conflicting => return refuse(LoopMoveRefusal::Rejected),
    }
    if !current(tx, node, context).await? {
        return refuse(LoopMoveRefusal::Rejected);
    }
    let fence = context.fence();
    let house = context.house();
    let floor =
        load_house_interior_in_transaction(tx, house, fence.scope_ownership_generation.get(), node)
            .await
            .map_err(load_error)?
            .items;
    let placed = floor
        .iter()
        .find(|placed| placed.item_instance_id == request.item);
    if placed.is_none() && !matches!(request.target, HouseFloorTarget::Tile { .. }) {
        return Ok(Plan::Done(HouseFloorOutcome::NotOnFloor));
    }
    let Some((definition, quantity, _)) =
        live_item(tx, request.item, *house.world_id().as_bytes(), false).await?
    else {
        return refuse(LoopMoveRefusal::Stale);
    };
    match request.count {
        None => {}
        Some(count) if count == quantity => {}
        Some(count) if count == 0 || count > quantity => return refuse(LoopMoveRefusal::Rejected),
        // The interior writer moves one whole item instance and cannot split a stack.
        Some(_) => return refuse(LoopMoveRefusal::NotSupported),
    }
    if let Some(placed) = placed {
        // The client dragged it out of a container or a worn slot that it has left since.
        if request.source_parent.is_some() || request.equipped_slot.is_some() {
            return refuse(LoopMoveRefusal::Stale);
        }
        let at = HouseActionContext::decode_spatial_position(&placed.spatial_position)
            .ok_or(DurabilityError::InvalidStoredState)?;
        if !HouseActionContext::within_reach(context.position(), at) {
            return Ok(Plan::Done(HouseFloorOutcome::TooFar));
        }
    }
    // An item without a stack class is not admitted to this kind of move, as outdoors.
    let admitted = |facts: Option<ItemDefinitionFacts>| {
        facts.is_some_and(|facts| facts.stack != ItemStackClass::Unknown)
    };
    let tile = matches!(request.target, HouseFloorTarget::Tile { .. });
    // Furniture that nobody can carry may still be pushed over the floor.
    if !admitted(if placed.is_some() && tile {
        content.loop_ground_facts(&definition)
    } else {
        content.loop_facts(&definition)
    }) {
        return refuse(LoopMoveRefusal::NotPickupable);
    }
    // Outdoors it shatters. The House writer retires nothing, and an intact one must not lie here.
    if placed.is_none()
        && definition.family == "Item"
        && oteryn_gameplay_quests::quest::reward_callbacks::breaks_on_drop(
            &definition.production_key,
            &definition.revision_ref,
        )
    {
        return refuse(LoopMoveRefusal::NotSupported);
    }
    let (action, backpack) = match request.target {
        HouseFloorTarget::Tile {
            position,
            stored_max,
            occupied,
        } => {
            if occupied && content.blocks_step(&definition) {
                return refuse(LoopMoveRefusal::Blocked);
            }
            let position = spatial_position(position);
            let lying = floor
                .iter()
                .filter(|item| item.spatial_position == position)
                .count();
            if lying > stored_max {
                return refuse(LoopMoveRefusal::Blocked);
            }
            (floor_action(tx, request, placed, position).await?, None)
        }
        HouseFloorTarget::MainBackpack | HouseFloorTarget::Container(_) => {
            let Some(placed) = placed else {
                return Ok(Plan::Done(HouseFloorOutcome::NotOnFloor));
            };
            let backpack = backpack_for(tx, content, request, &definition, quantity).await?;
            (
                HouseItemAction::Take {
                    placement: placed.placement_transaction_id,
                    provenance_revision: placed.provenance_revision,
                },
                Some(backpack),
            )
        }
    };
    let access = sqlx::query(
        "SELECT acl_revision::text AS acl_revision, guild_revisions \
           FROM game_house_access(encode($1,'hex')::uuid,$2,encode($3,'hex')::uuid)",
    )
    .bind(house.world_id().as_bytes().as_slice())
    .bind(house.house_key())
    .bind(fence.character_id.as_bytes().as_slice())
    .fetch_optional(&mut **tx)
    .await?;
    let Some(access) = access else {
        return refuse(LoopMoveRefusal::HouseAccess);
    };
    let facts = sqlx::query(
        "SELECT content_revision, ruleset_revision, \
                EXISTS(SELECT 1 FROM game_item_bindings \
                        WHERE item_instance_id = encode($2,'hex')::uuid) AS bound \
           FROM game_character_roots WHERE character_id = encode($1,'hex')::uuid",
    )
    .bind(fence.character_id.as_bytes().as_slice())
    .bind(request.item.as_slice())
    .fetch_one(&mut **tx)
    .await?;
    Ok(Plan::Write {
        request: Box::new(HouseItemRequest {
            command,
            house: house.clone(),
            item_instance_id: request.item,
            action,
            expected_acl_revision: access
                .try_get::<String, _>("acl_revision")?
                .parse::<u64>()
                .map_err(|_| DurabilityError::InvalidStoredState)?,
            expected_guild_revisions: access.try_get("guild_revisions")?,
            backpack,
            content_revision: facts.try_get("content_revision")?,
            ruleset_revision: facts.try_get("ruleset_revision")?,
            sim_revision: SIM_REVISION.into(),
        }),
        bound: facts.try_get("bound")?,
    })
}

async fn floor_action(
    tx: &mut Transaction<'_, Postgres>,
    request: &Request,
    placed: Option<&HouseInteriorLoadedItem>,
    position: Vec<u8>,
) -> LoopResult<HouseItemAction> {
    Ok(match placed {
        Some(placed) => HouseItemAction::TileMove {
            placement: placed.placement_transaction_id,
            provenance_revision: placed.provenance_revision,
            position,
        },
        None => HouseItemAction::Place {
            source: carried_source(tx, request).await?,
            position,
        },
    })
}

/// A writer refusal wrote nothing. `bound` tells the owner of a character-bound item why the
/// writer denied access.
fn refusal(error: HouseWriterError, bound: bool) -> Result<LoopMoveRefusal, DurabilityError> {
    Ok(match error {
        HouseWriterError::NoAccess if bound => LoopMoveRefusal::Rejected,
        HouseWriterError::NoAccess => LoopMoveRefusal::HouseAccess,
        HouseWriterError::NotHouseTile => LoopMoveRefusal::Blocked,
        HouseWriterError::StorageFull | HouseWriterError::InventoryFull => LoopMoveRefusal::NoRoom,
        HouseWriterError::SourceChanged
        | HouseWriterError::AccessChanged
        | HouseWriterError::ContentChanged
        | HouseWriterError::NotCurrent
        | HouseWriterError::ConflictingOccurrence => LoopMoveRefusal::Stale,
        HouseWriterError::ItemHasContents => LoopMoveRefusal::NotSupported,
        HouseWriterError::NoChange
        | HouseWriterError::HouseClosed
        | HouseWriterError::RetryBudgetExhausted
        | HouseWriterError::InvalidInput
        | HouseWriterError::Audit(_) => LoopMoveRefusal::Rejected,
        // PostgreSQL rolled the whole move back.
        HouseWriterError::Durability(
            DurabilityError::CommitRejected | DurabilityError::CommitTransactionTimeout,
        ) => LoopMoveRefusal::Rejected,
        HouseWriterError::Durability(error) => return Err(error),
    })
}

impl DurabilityRoot {
    /// Move one whole item onto, off or over the floor of the actor's current House. The caller
    /// checked reach, collision and doors of a target tile.
    pub async fn commit_house_floor_move<C: ItemLoopContent>(
        &self,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        context: &HouseActionContext,
        command: CommandRef,
        content: &C,
        request: HouseFloorMove<'_>,
    ) -> crate::durability::CheckoutResult<HouseFloorOutcome> {
        crate::durability::CheckoutResult::classify(
            self.house_floor_move(recovery, node, context, command, content, request)
                .await,
        )
    }

    async fn house_floor_move<C: ItemLoopContent>(
        &self,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        context: &HouseActionContext,
        command: CommandRef,
        content: &C,
        request: HouseFloorMove<'_>,
    ) -> Result<HouseFloorOutcome, DurabilityError> {
        let fence = context.fence();
        let wire = request.binding.map(|binding| binding.wire.to_vec());
        let slot = request.slot;
        let request = Request {
            context: context.clone(),
            item: request.item,
            count: request.count,
            target: request.target,
            wire: wire.clone(),
            source_parent: request.binding.and_then(|binding| binding.source_parent),
            equipped_slot: request.equipped_slot,
        };
        let slot = slot.map(|slot| ViewSlot {
            slot,
            content_digest: content.loop_content_digest(),
        });
        let record = recovery
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let proof = node.clone();
        let mut content = content;
        let planned = self
            .issue_semantic_pass_in_turn()
            .await?
            .run_with_context(&mut content, move |holder, deadline, content| {
                Box::pin(async move {
                    let content: &C = content;
                    let mut tx =
                        super::super::super::db::begin_semantic_transaction(holder, deadline)
                            .await?;
                    assert_recovery_fence(&mut tx, &record).await?;
                    match plan(&mut tx, &proof, command, content, &request).await {
                        Ok(plan) => {
                            finish_receipt_read(tx, deadline).await?;
                            Ok(plan)
                        }
                        // Dropping the transaction releases every lock of the look.
                        Err(error) => loop_error(error)
                            .map(|refusal| Plan::Done(HouseFloorOutcome::Refused(refusal))),
                    }
                })
            })
            .await?;
        let (request, bound) = match planned {
            Plan::Done(outcome) => return Ok(outcome),
            Plan::Write { request, bound } => (*request, bound),
        };
        let candidate = match self
            .freeze_house_item_from_wire(recovery, node, fence, request, wire)
            .await
        {
            Ok(candidate) => candidate,
            Err(error) => return refusal(error, bound).map(HouseFloorOutcome::Refused),
        };
        match self
            .commit_house_item_at(recovery, node, fence, &candidate, slot)
            .await
        {
            Ok(_) => Ok(HouseFloorOutcome::Moved),
            Err(error) => refusal(error, bound).map(HouseFloorOutcome::Refused),
        }
    }
}
