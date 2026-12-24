//! Moves inside the carried tree answered from memory (channel memory save design 8.3, step 4).
//!
//! The move is planned from the copy of what the Character carries with the rules of the item
//! loop owner, checked against the live actor, and put into the list of the Channel as one
//! entry. Its ordinary transaction with all its guards is written behind the game.
//!
//! Only a move between the main backpack and carried containers is answered. The Ground, worn
//! equipment, a depot, a House, an Inbox and corpses stay with their owners, and so does every
//! move of a Character whose items could complete a collect quest: the transaction decides that.
use super::super::channel_journal::{ChannelJournal, NotRecorded};
use super::super::item_use::from_memory::{PLANS, SAVED_WITHIN};
use super::super::quest_collections;
use super::*;
use crate::content::native_gameplay::NativeGameplayState;
use crate::durability::item_loop_move::queued::{CarriedMove, MoveIds, plan_carried_move};
use crate::durability::item_transfer::{ItemWeightLookup, ItemWeightRefused};
use crate::durability::item_use::ItemUseInventory;
use tokio::time::Instant;

mod loot;

const GOLD_POUCH: &str = "oteryn:item.tibia.i23721";

/// The rules of one admitted generation, owned, because the save runs after the command.
struct CarriedItems(Arc<NativeGameplayState>);

impl CarriedItems {
    fn rules(&self) -> NativeItemWeights<'_> {
        NativeItemWeights(&self.0)
    }

    /// A container made for carrying things. A corpse can lie in a backpack too, but it decays
    /// at a time that only the stored rows know.
    fn is_plain_container(&self, definition: &TypedDefinitionRef) -> bool {
        use crate::content::{ReferenceEquipmentSlot, ReferenceItemField::Known};
        if definition.production_key == GOLD_POUCH || self.rules().is_quiver(definition) {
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
enum Turn {
    Answered(LoopMoveResult),
    /// This move needs its owner and its transaction.
    NotFromMemory,
    /// The carried items moved. Plan again.
    Again,
    /// A commit-first action has the Character.
    Frozen,
}

const fn rejected() -> Turn {
    Turn::Answered(LoopMoveResult::Refused(LoopMoveRefusal::Rejected))
}

impl ComposedFreshAdmission<'_, '_, '_> {
    /// Whether `command` is the last move that memory answered. Its answer was lost.
    pub(in crate::gameplay_transport) async fn repeats_move_from_memory(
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

    /// One move of command 9 inside the carried tree. `None` leaves it to the owners that read
    /// and write the database; nothing has happened then.
    pub(in crate::gameplay_transport) async fn move_carried_from_memory(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        request: LoopMove,
    ) -> Option<LoopMoveResult> {
        let ItemKey::Instance(item) = request.item else {
            return None;
        };
        let destination = match request.target {
            LoopTarget::MainBackpack => LoopDestination::MainBackpack,
            LoopTarget::Container(ItemKey::Instance(container)) => {
                LoopDestination::Container(container)
            }
            LoopTarget::Container(_) | LoopTarget::Ground(_) => return None,
        };
        let fence = command
            .item_fence
            .filter(|fence| fence.game_session_id == command.game_session_id)?;
        let reference = CommandRef::new(
            command.game_session_id,
            CommandId::new(command.command_id).ok()?,
        );
        let wanted = LoopMoveRequest {
            item,
            destination,
            pickup_cell: None,
            count: request.count,
        };
        let (journal, saved) = self.journal_of(&fence)?;
        let deadline = Instant::now() + SAVED_WITHIN;
        let mut result = LoopMoveResult::Refused(LoopMoveRefusal::Rejected);
        for _ in 0..PLANS {
            if self.repeats_move_from_memory(actor, command).await {
                result = LoopMoveResult::Committed;
                break;
            }
            let copy = self.carried_copy(journal, saved, fence).await?;
            if quest_collections::carries_a_collection(self, &copy) {
                return None;
            }
            match self
                .carried_move_turn(
                    actor,
                    (fence, reference),
                    (&wanted, request.slot),
                    (journal, &copy),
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
    async fn carried_move_turn(
        &self,
        actor: ExactActorRef,
        (fence, command): (CurrentCharacterItemFence, CommandRef),
        (request, slot): (&LoopMoveRequest, Option<u32>),
        (journal, carried): (&ChannelJournal, &Arc<ItemUseInventory>),
    ) -> Turn {
        let session = fence.game_session_id;
        let Some(content) = self
            .active_generation
            .and_then(crate::content::ActiveGeneration::shared_native_gameplay)
        else {
            return Turn::NotFromMemory;
        };
        let (runtime, mut states) = self.runtime_with_spell_states().await;
        let states = &mut *states;
        let native = native_for_move(
            &runtime,
            self.active_generation,
            states.is_dead(actor),
            states.has_pending_spell_commit(actor, session),
        );
        // Whatever is not plainly fine is refused by the owner in its own words.
        if self.source_boss_publishing(session)
            || !native.is_some_and(|native| {
                item_move_current(
                    self,
                    &runtime,
                    states,
                    actor,
                    fence,
                    native,
                    self.has_pending_quest_callback(session),
                )
            })
        {
            return Turn::NotFromMemory;
        }
        if !self
            .states
            .player_trades
            .physical(session, Some(request.item))
        {
            return rejected();
        }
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
        let content = Arc::new(CarriedItems(content));
        let planned = match plan_carried_move(
            carried,
            &*content,
            |definition| content.is_plain_container(definition),
            (request, slot),
            ids,
        ) {
            CarriedMove::Planned(planned) => planned,
            CarriedMove::Refused(refusal) => {
                return Turn::Answered(LoopMoveResult::Refused(refusal));
            }
            CarriedMove::NotFromMemory => return Turn::NotFromMemory,
        };
        if !states.item_uses.admit_move(
            &runtime,
            (actor, session),
            &planned.touches(),
            self.owner_ms(),
        ) {
            return Turn::NotFromMemory;
        }
        let (entry, after) = planned.into_queued(&fence, command, content);
        match journal.record_item(entry, carried, after) {
            Ok(()) => {
                states
                    .item_uses
                    .moved(actor, session, command.command_id().get());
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
}
