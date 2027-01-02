//! Moves inside the carried tree answered from memory (channel memory save design 8.3, step 4).
//!
//! The move is planned from the copy of what the Character carries with the rules of the item
//! loop owner, checked against the live actor, and put into the list of the Channel as one
//! entry. Its ordinary transaction with all its guards is written behind the game.
//!
//! A move between the main backpack and carried containers is answered, and a drop of a plain
//! carried item on a plain tile. A drop is shown to everybody by [`loop_ground`] while it waits.
//! While it does, a player beside it may pick it up from memory too: the pickup is saved right
//! behind the drop. A pickup of a stored item is not answered: a monster, a raid, a sweep or
//! another player may take it between the answer and the save, so it commits by itself. Plain gear
//! goes on and off in [`equip`]. A depot, a House and an Inbox stay with their owners, and so does
//! every move of a Character whose items could complete a collect quest: the transaction decides that.

pub mod equip;
pub mod loot;
pub mod quick_loot;

use crate::content::native_gameplay::NativeGameplayState;
use crate::durability::ground_cell_limit::GROUND_CELL_ROOT_LIMIT;
use crate::durability::item_loop_move::queued::{
    CarriedMove, MoveIds, plan_carried_move, plan_dropped_pickup,
};
use crate::durability::item_loop_move::{
    ITEM_LOOP_CHANNEL_DROPS_MAX, ItemLoopContent, LoopDestination, LoopGround, LoopGroundItem,
    LoopMoveRefusal, LoopMoveRequest,
};
use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::item_transfer::{
    CurrentCharacterItemFence, ItemDefinitionFacts, ItemWeightLookup, ItemWeightRefused,
};
use crate::durability::item_use::ItemUseInventory;
use crate::foundation::{CommandId, CommandRef, ExactActorRef};
use crate::gameplay_transport::host::{MovementHost, MovementOwner};
use crate::gameplay_transport::loop_move::{
    TILE_ITEMS_MAX, dreamer_ring, floor_assembly, ground_add, ground_teleport, in_reach,
    item_move_current, items_on_tile, seed_drop, throw_clear,
};
use crate::map::overlay::{TilePos, map_revision};
use crate::map::view::MapFacts as _;
use oteryn_gameplay_dispatch_core::gameplay_transport::channel_journal::{
    ChannelJournal, NotRecorded,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::UseCommand;
use oteryn_gameplay_dispatch_core::gameplay_transport::equipment_move::native_for_move;
use oteryn_gameplay_dispatch_core::gameplay_transport::item_move::{
    LoopMove, LoopMoveResult, LoopTarget,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::item_ref_admission::{
    NativeItemWeights, pinned_index,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::item_use::SAVED_BEFORE_COMMAND;
use oteryn_gameplay_dispatch_core::gameplay_transport::item_use::from_memory::{
    PLANS, SAVED_WITHIN,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::item_view::ItemKey;
use oteryn_gameplay_dispatch_core::gameplay_transport::loop_move::{ground_cell, sha256_revision};
use oteryn_protocol_oteryn::item_view::WorldTilePosition;
use std::sync::Arc;
use tokio::time::Instant;

/// How far from a player a command may use an item on the Ground.
/// A player reaches one tile, and a throw from there ends up to eight further.
pub const DROP_REACH: u32 = 9;

/// The rules of one admitted generation, owned, because the save runs after the command.
pub struct CarriedItems(pub Arc<NativeGameplayState>);

impl CarriedItems {
    pub fn rules(&self) -> NativeItemWeights<'_> {
        NativeItemWeights(&self.0)
    }

    /// Whether the item is a corpse, or burns down or turns into something else by itself. The
    /// time of such an item is in the stored rows. An item without a policy counts as one.
    pub fn changes_with_time(&self, definition: &TypedDefinitionRef) -> bool {
        use crate::content::ReferenceItemField::Known;
        self.0
            .item_policy(&definition.production_key, &definition.revision_ref)
            .is_none_or(|policy| matches!(policy.record().semantics.temporal, Known(_)))
            || self.loop_native_corpse_facts(definition).is_some()
    }

    /// A container made for carrying things. A corpse can lie in a backpack too, but it decays
    /// at a time that only the stored rows know.
    pub fn is_plain_container(&self, definition: &TypedDefinitionRef) -> bool {
        use crate::content::ReferenceEquipmentSlot;
        use crate::content::ReferenceItemField::Known;
        if definition.production_key
            == oteryn_gameplay_dispatch_core::gameplay_transport::loop_move::MOVEMENT_ITEMS
                .gold_pouch
            || self.rules().is_quiver(definition)
        {
            return true;
        }
        let Some(policy) = self
            .0
            .item_policy(&definition.production_key, &definition.revision_ref)
        else {
            return false;
        };
        let record = policy.record();
        record
            .authoring
            .taxonomy
            .as_ref()
            .is_some_and(|taxonomy| taxonomy.primary.eq_ignore_ascii_case("containers"))
            || matches!(&record.semantics.equipment, Known(equipment)
                if matches!(&equipment.patterns, Known(patterns) if patterns.iter().any(
                    |pattern| pattern.primary_slot == Known(ReferenceEquipmentSlot::Container))))
    }
}

impl ItemWeightLookup for CarriedItems {
    fn generation_digest(&self) -> [u8; 32] {
        self.rules().generation_digest()
    }
    fn weight_of(&self, definition: &TypedDefinitionRef) -> Result<u32, ItemWeightRefused> {
        self.rules().weight_of(definition)
    }
}

impl ItemLoopContent for CarriedItems {
    fn npc_outfit_content(&self) -> Option<&NativeGameplayState> {
        Some(&self.0)
    }
    fn loop_content_digest(&self) -> [u8; 32] {
        self.rules().loop_content_digest()
    }
    fn loop_facts(&self, definition: &TypedDefinitionRef) -> Option<ItemDefinitionFacts> {
        self.rules().loop_facts(definition)
    }
    fn loop_ground_facts(&self, definition: &TypedDefinitionRef) -> Option<ItemDefinitionFacts> {
        self.rules().loop_ground_facts(definition)
    }
    fn blocks_step(&self, definition: &TypedDefinitionRef) -> bool {
        self.rules().blocks_step(definition)
    }
    fn loop_native_corpse_facts(
        &self,
        definition: &TypedDefinitionRef,
    ) -> Option<ItemDefinitionFacts> {
        self.rules().loop_native_corpse_facts(definition)
    }
    fn loop_definition(&self, reference: u32) -> Option<TypedDefinitionRef> {
        self.rules().loop_definition(reference)
    }
    fn is_quiver(&self, definition: &TypedDefinitionRef) -> bool {
        self.rules().is_quiver(definition)
    }
    fn is_ammunition(&self, definition: &TypedDefinitionRef) -> bool {
        self.rules().is_ammunition(definition)
    }
    fn managed_item_category(
        &self,
        definition: &TypedDefinitionRef,
    ) -> Option<oteryn_gameplay_items::quick_loot::LootCategory> {
        self.rules().managed_item_category(definition)
    }
    fn loot_category(
        &self,
        definition: &TypedDefinitionRef,
    ) -> oteryn_gameplay_items::quick_loot::LootCategory {
        self.rules().loot_category(definition)
    }
}

/// One look at a move.
pub enum Turn {
    Answered(LoopMoveResult),
    /// This move needs its owner and its transaction.
    NotFromMemory,
    /// The carried items moved. Plan again.
    Again,
    /// A commit-first action has the Character.
    Frozen,
}

pub const fn rejected() -> Turn {
    Turn::Answered(LoopMoveResult::Refused(LoopMoveRefusal::Rejected))
}

impl<H: MovementHost> MovementOwner<'_, '_, '_, '_, H> {
    /// Whether `command` is the last move that memory answered. Its answer was lost.
    pub async fn repeats_move_from_memory(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
    ) -> bool {
        if self.states.journal.get().is_none() {
            return false;
        }
        let (_runtime, states) = self.runtime_with_spell_states().await;
        states
            .item_uses
            .last_move(actor, command.game_session_id)
            .is_some_and(|last| last == command.command_id)
    }

    /// One move of command 9 inside the carried tree, or a drop from it. `None` leaves it to the
    /// owners that read and write the database; nothing has happened then.
    pub async fn move_carried_from_memory(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        request: LoopMove,
    ) -> Option<LoopMoveResult> {
        let ItemKey::Instance(item) = request.item else {
            return None;
        };
        let fence = command
            .item_fence
            .filter(|fence| fence.game_session_id == command.game_session_id)?;
        let reference = CommandRef::new(
            command.game_session_id,
            CommandId::new(command.command_id).ok()?,
        );
        let (journal, saved) = self.journal_of(&fence)?;
        let deadline = Instant::now() + SAVED_WITHIN;
        let mut result = LoopMoveResult::Refused(LoopMoveRefusal::Rejected);
        for _ in 0..PLANS {
            if self.repeats_move_from_memory(actor, command).await {
                result = LoopMoveResult::Committed;
                break;
            }
            let lying = journal
                .unsaved_drops()
                .into_iter()
                .find(|drop| drop.item.item_instance_id == item);
            let (copy, lifted) = match lying {
                Some(drop) => {
                    let (copy, limit) = self.host.carried_up_to(journal, saved, fence).await?;
                    (copy, Some((drop, limit)))
                }
                // What was put down is often taken up again, and that needs the weight limit. It
                // is read with the copy while nothing is unsaved.
                None if matches!(request.target, LoopTarget::Ground(_))
                    && journal.carried_with_limit(saved).is_none()
                    && !journal.owes_items(saved.game_session) =>
                {
                    let (copy, _) = self.host.carried_up_to(journal, saved, fence).await?;
                    (copy, None)
                }
                None => (self.carried_copy(journal, saved, fence).await?, None),
            };
            if self.host.carries_a_collection(&copy) {
                return None;
            }
            match self
                .carried_move_turn(
                    actor,
                    (fence, reference),
                    (item, request),
                    journal,
                    (&copy, lifted),
                )
                .await
            {
                Turn::Answered(known) => {
                    result = known;
                    break;
                }
                Turn::NotFromMemory => return None,
                Turn::Again => {}
                Turn::Frozen => {
                    if tokio::time::timeout_at(deadline, journal.thawed(&[saved]))
                        .await
                        .is_err()
                    {
                        break;
                    }
                }
            }
        }
        if result == LoopMoveResult::Committed {
            // ATTACK-2: as after a stored move.
            self.states
                .attack
                .lock()
                .await
                .forget_weapon(actor, command.game_session_id);
        }
        Some(result)
    }

    /// Check, plan and record one move without a wait between the check and the record.
    pub async fn carried_move_turn(
        &self,
        actor: ExactActorRef,
        (fence, command): (CurrentCharacterItemFence, CommandRef),
        (item, wanted): ([u8; 16], LoopMove),
        journal: &ChannelJournal,
        (carried, lifted): (&Arc<ItemUseInventory>, Option<(Arc<LoopGroundItem>, u64)>),
    ) -> Turn {
        let session = fence.game_session_id;
        let Some(content) = self
            .active_generation
            .and_then(crate::content::ActiveGeneration::shared_native_gameplay)
        else {
            return Turn::NotFromMemory;
        };
        let (mut runtime, mut states) = self.runtime_with_spell_states().await;
        let states = &mut *states;
        let native = native_for_move(
            &runtime,
            self.active_generation,
            states.is_dead(actor),
            states.has_pending_spell_commit(actor, session),
        );
        // Whatever is not plainly fine is refused by the owner in its own words.
        if self.host.source_boss_publishing(session)
            || !native.is_some_and(|native| {
                item_move_current(
                    self,
                    &runtime,
                    states,
                    actor,
                    fence,
                    native,
                    self.host.has_pending_quest_callback(session),
                )
            })
        {
            return Turn::NotFromMemory;
        }
        if !self.states.player_trades.physical(session, Some(item)) {
            return rejected();
        }
        let content = Arc::new(CarriedItems(content));
        let destination = match wanted.target {
            LoopTarget::MainBackpack => LoopDestination::MainBackpack,
            LoopTarget::Container(ItemKey::Instance(container)) => {
                LoopDestination::Container(container)
            }
            LoopTarget::Container(_) => return Turn::NotFromMemory,
            LoopTarget::Ground(_) if lifted.is_some() => return Turn::NotFromMemory,
            LoopTarget::Ground(to) => {
                let decays = definition_of(carried, item)
                    .is_none_or(|definition| content.changes_with_time(definition));
                // What keeps a creature from stepping there is stored at once: steps look for it
                // in the store.
                let blocks = definition_of(carried, item)
                    .is_none_or(|definition| content.blocks_step(definition));
                if decays || blocks || runtime.has_corpse_item_binding(item) {
                    return Turn::NotFromMemory;
                }
                match self.plain_tile(&mut runtime, (actor, journal), to) {
                    Some(ground) => LoopDestination::Ground(ground),
                    None => return Turn::NotFromMemory,
                }
            }
        };
        let request = LoopMoveRequest {
            item,
            destination,
            pickup_cell: lifted
                .as_ref()
                .map(|(drop, _)| drop.item.ground.spatial_position.clone()),
            count: wanted.count,
        };
        let ids = || {
            Some(MoveIds {
                transaction: crate::operator_files::uuid_v7().ok()?,
                event: crate::operator_files::uuid_v7().ok()?,
                fresh: crate::operator_files::uuid_v7().ok()?,
            })
        };
        let Some(ids) = ids() else {
            return Turn::NotFromMemory;
        };
        let ordinary = |definition: &TypedDefinitionRef| content.is_plain_container(definition);
        let planned = match &lifted {
            // Too far is said by the owner, which also walks there.
            Some((drop, _)) if !self.reaches_drop(&mut runtime, actor, drop) => {
                return Turn::NotFromMemory;
            }
            Some((drop, limit)) => plan_dropped_pickup(
                (carried, *limit),
                drop,
                &*content,
                ordinary,
                (&request, wanted.slot),
                ids,
            ),
            None => plan_carried_move(carried, &*content, ordinary, (&request, wanted.slot), ids),
        };
        let planned = match planned {
            CarriedMove::Planned(planned) => planned,
            CarriedMove::Refused(refusal) => {
                return Turn::Answered(LoopMoveResult::Refused(refusal));
            }
            CarriedMove::NotFromMemory => return Turn::NotFromMemory,
        };
        if (lifted.is_some() && self.host.carries_a_collection(&planned.after))
            || !states.item_uses.admit_move(
                &runtime,
                (actor, session),
                &planned.touches(),
                self.host.owner_ms(),
            )
        {
            return Turn::NotFromMemory;
        }
        let (entry, after) = planned.into_queued(&fence, command, content, &self.spell_lane);
        match journal.record_item(entry, carried, after) {
            Ok(()) => {
                states
                    .item_uses
                    .moved(actor, session, command.command_id().get());
                let to = match wanted.target {
                    LoopTarget::Ground(to) => Some(to),
                    LoopTarget::MainBackpack | LoopTarget::Container(_) => None,
                };
                if to.is_some() || lifted.is_some() {
                    self.states.browse_fields.committed_move(wanted.item, to);
                    self.states.loop_ground.invalidate_items();
                }
                if lifted.is_some() {
                    // Between the save of the drop and that of the pickup the stored Ground has
                    // the item, so that time is kept short.
                    journal.save_early();
                }
                Turn::Answered(LoopMoveResult::Committed)
            }
            Err(NotRecorded::Differs) => Turn::Again,
            Err(NotRecorded::Frozen) => Turn::Frozen,
            Err(
                NotRecorded::Off
                | NotRecorded::Brake
                | NotRecorded::Held
                | NotRecorded::Full
                | NotRecorded::Ended
                | NotRecorded::Closed,
            ) => rejected(),
        }
    }

    /// Whether `actor` stands beside an item that was dropped here.
    pub fn reaches_drop(
        &self,
        runtime: &mut crate::foundation::ChannelRuntimeV1,
        actor: ExactActorRef,
        drop: &LoopGroundItem,
    ) -> bool {
        let at = oteryn_gameplay_dispatch_core::gameplay_transport::bundle_map_position::bundle_map_position(runtime, self.movement_cells(), actor)
            .map(|at| (at.at.x, at.at.y, at.at.floor));
        let cell = crate::durability::spell_items_abi::decode_ground_cell(
            &drop.item.ground.spatial_position,
        )
        .ok()
        .and_then(|cell| Some((cell.x, cell.y, i16::try_from(cell.z).ok()?)));
        at.zip(cell).is_some_and(|(at, cell)| in_reach(at, cell))
    }

    /// The Ground cell of a drop on `to`, if the tile has no rule of its own and surely has room.
    /// A House, a mailbox, a teleport and every tile that does something with a dropped item are
    /// left to their owners.
    pub fn plain_tile(
        &self,
        runtime: &mut crate::foundation::ChannelRuntimeV1,
        (actor, journal): (ExactActorRef, &ChannelJournal),
        to: WorldTilePosition,
    ) -> Option<LoopGround> {
        let map = self.bundle_map()?;
        let index = pinned_index(runtime, self.active_generation)?;
        let (frame, digest) = {
            let pin = runtime.content_pin();
            (pin.frame_binding_digest(), pin.server_artifact_digest())
        };
        let at = oteryn_gameplay_dispatch_core::gameplay_transport::bundle_map_position::bundle_map_position(runtime, self.movement_cells(), actor)?;
        let base = at.map.overlay.base().clone();
        let at = (at.at.x, at.at.y, at.at.floor);
        let hops = ground_teleport::drop_position(&base, self.movement_cells(), at, to).ok()?;
        let tile = TilePos {
            x: to.x.try_into().ok()?,
            y: to.y.try_into().ok()?,
            floor: to.floor.try_into().ok()?,
        };
        let beside = in_reach(at, (to.x, to.y, to.floor));
        let ground = self.states.loop_ground.throw_picture(beside)?;
        if hops.is_some()
            || !throw_clear(&ground, map, at, to)
            || map.facts.house_tile(tile)
            || oteryn_gameplay_dispatch_core::gameplay_transport::mail::mailbox::mailbox_at(
                map, index, tile,
            )
            .is_some()
            || dreamer_ring::target(map, to, digest, self.reset_epoch).is_some()
            || seed_drop::target(map, Some(&*ground), to, digest, self.reset_epoch).is_some()
            || floor_assembly::target(map, to, digest, self.reset_epoch).is_some()
            || ground_add::rule_at(to).is_some()
        {
            return None;
        }
        // The last picture may be a moment old, so memory uses only half of each limit.
        let cell = ground_cell(to.x, to.y, to.floor);
        let unsaved = journal.unsaved_drops();
        let lying = ground
            .overlay()
            .tile(tile)
            .map_or(0, |tile| tile.added().len())
            + unsaved
                .iter()
                .filter(|drop| drop.item.ground.spatial_position == cell)
                .count()
            + journal
                .unsaved_corpses()
                .iter()
                .filter(|corpse| corpse.cell == cell)
                .count()
            + journal.held_on_cell(&cell);
        // A tile that may be too full for a player is left to the owner, which counts it.
        let stored = ground
            .overlay()
            .tile(tile)
            .map_or(0, |tile| tile.added().len());
        let items = items_on_tile(ground.overlay(), &ground.facts(&map.facts), to)?;
        if items + lying.saturating_sub(stored) > TILE_ITEMS_MAX {
            return None;
        }
        let all = ground.ordinals.len() + unsaved.len();
        if ground.overlay().base().digest() != base.digest()
            || lying >= GROUND_CELL_ROOT_LIMIT / 2
            || !i64::try_from(all).is_ok_and(|all| all < ITEM_LOOP_CHANNEL_DROPS_MAX / 2)
        {
            return None;
        }
        Some(LoopGround {
            spatial_position: cell,
            map_revision: map_revision(&base),
            content_revision: sha256_revision(digest),
            placement_context: frame.to_vec(),
        })
    }

    /// Before an owner reads or writes the stored Ground for `session`: what anybody dropped or
    /// picked up near the player is saved. `false` when it is not saved in time. The caller holds no lane.
    pub async fn save_drops_near(&self, session: crate::foundation::GameSessionId) -> bool {
        let Some(journal) = self.states.journal.get() else {
            return true;
        };
        if journal.unsaved_drops().is_empty() && journal.unsaved_pickups().is_empty() {
            return true;
        }
        let at = {
            let runtime = self.runtime.lock().await;
            runtime
                .positioned_player_for_session(session)
                .ok()
                .flatten()
                .map(|(_, snapshot)| snapshot.position())
        };
        let Some(at) = at else {
            return true;
        };
        journal
            .drops_saved(
                |cell| {
                    crate::durability::spell_items_abi::decode_ground_cell(cell).is_ok_and(|cell| {
                        cell.x.abs_diff(at.x) <= DROP_REACH && cell.y.abs_diff(at.y) <= DROP_REACH
                    })
                },
                Instant::now() + SAVED_BEFORE_COMMAND,
            )
            .await
    }
}

/// The definition of a carried item that lies in the backpack or a container of it.
pub fn definition_of(carried: &ItemUseInventory, item: [u8; 16]) -> Option<&TypedDefinitionRef> {
    carried
        .backpack
        .iter()
        .flat_map(|bag| &bag.entries)
        .chain(carried.nested.iter().map(|(_, entry)| entry))
        .find(|entry| entry.item.item_instance_id == item)
        .map(|entry| &entry.item.definition)
}
