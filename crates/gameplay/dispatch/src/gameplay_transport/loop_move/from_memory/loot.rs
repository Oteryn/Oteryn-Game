//! An entry of an open corpse into the main backpack, answered from memory (channel memory save
//! design 8.3, step 5).
//!
//! All players of the Channel take from one copy of the corpse, so of two who want one item the
//! second finds it gone. The ordinary TRANSFER with all its guards is written behind the game: the
//! owner window, the custody and the capacity are decided again there.
//!
//! Left to its transaction: a corpse of a player, a full backpack or one that is too heavy, items
//! that could complete a collect quest, and everything while a writer of all corpses waits.
use super::*;
use crate::durability::item_transfer::queued::{
    CorpseCopy, CorpseLoot, LastingCapacity, LootFacts, LootIds, carried_limit, plan_corpse_loot,
};
use crate::durability::item_transfer::{
    BackpackEntry, ItemTransferDestination, ItemTransferError, ItemTransferRequest,
};
use crate::gameplay_transport::channel_journal::Corpses;
use crate::gameplay_transport::item_ref_admission::bound_corpse_for_key;
use crate::gameplay_transport::item_use::from_memory::{SAVED_BEFORE_COMMAND, StoredItems};
use crate::gameplay_transport::item_view::corpse_open::within_reach;
use crate::gameplay_transport::world_spatial::ActorPosition;
use crate::interaction_chest_use::entry_chest;

impl ComposedFreshAdmission<'_, '_, '_> {
    /// Command 9 from the open corpse `corpse` into the main backpack. `None` leaves it to the
    /// owner that reads and writes the database; nothing has happened then.
    pub(in crate::gameplay_transport) async fn take_corpse_entry_from_memory(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        corpse: ItemKey,
        entry: ItemKey,
    ) -> Option<LoopMoveResult> {
        let ItemKey::Instance(entry) = entry else {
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
        let bound = bound_corpse_for_key(&*self.runtime.lock().await, corpse)?
            .item
            .item_instance_id;
        let deadline = Instant::now() + SAVED_WITHIN;
        for _ in 0..PLANS {
            if self.repeats_move_from_memory(actor, command).await {
                return Some(LoopMoveResult::Committed);
            }
            if !journal.may_loot() {
                return None;
            }
            let held = self.corpse_copy(journal, fence, bound).await?;
            let (carried, limit) = self.carried_up_to(journal, saved, fence).await?;
            match self
                .loot_turn(
                    actor,
                    (fence, reference),
                    (corpse, entry),
                    journal,
                    (&carried, limit, &held),
                )
                .await
            {
                Turn::Answered(known) => return Some(known),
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
        Some(LoopMoveResult::Refused(LoopMoveRefusal::Rejected))
    }

    /// The copy of the corpse that all players take from.
    async fn corpse_copy(
        &self,
        journal: &ChannelJournal,
        fence: CurrentCharacterItemFence,
        corpse: [u8; 16],
    ) -> Option<Arc<CorpseCopy>> {
        if let Some(known) = journal.corpse(corpse) {
            return Some(known);
        }
        let read = journal.begin_corpse_read(corpse)?;
        let stored = self
            .root
            .read_corpse_copy(self.character, fence.runtime_scope, corpse)
            .await
            .ok()??;
        let copy = Arc::new(stored.copy);
        // The window began before the answer, so it ends here a little later than it does there.
        let free = Instant::now() + stored.exclusive;
        journal
            .keep_corpse(read, Arc::clone(&copy), free)
            .then_some(copy)
    }

    /// What is carried and the most that it may weigh. The first loot reads both, and with
    /// nothing unsaved: what weighs but is not in the copy is known to the stored rows only.
    pub(super) async fn carried_up_to(
        &self,
        journal: &ChannelJournal,
        saved: crate::durability::channel_batch::SaveSession,
        fence: CurrentCharacterItemFence,
    ) -> Option<(Arc<ItemUseInventory>, u64)> {
        if let Some(known) = journal.carried_with_limit(saved) {
            return Some(known);
        }
        let native = self
            .active_generation
            .and_then(crate::content::ActiveGeneration::native_gameplay)?;
        if self.save_before_stored_items(&fence).await != StoredItems::Saved {
            return None;
        }
        let read = journal.begin_carried_read(saved)?;
        let stored = self
            .root
            .read_item_use_inventory(self.character, self.holder, fence)
            .await
            .ok()?;
        let weights = NativeItemWeights(native);
        let capacity = self
            .root
            .read_inventory_capacity(
                self.character,
                self.holder,
                fence,
                None,
                &LastingCapacity(&weights),
            )
            .await
            .ok()??;
        // With an unknown weight nothing fits, so its transaction decides and this is not read
        // for every item again.
        let limit = carried_limit(&stored, capacity, &weights).unwrap_or(0);
        let stored = Arc::new(stored);
        journal
            .keep_carried_up_to(read, Arc::clone(&stored), Some(limit))
            .then_some((stored, limit))
    }

    /// Whether nothing keeps the player from taking items now. Whatever is not plainly fine is
    /// refused by the owner in its own words.
    pub(super) fn may_take_from_corpses(
        &self,
        runtime: &crate::foundation::ChannelRuntimeV1,
        states: &crate::gameplay_transport::actor_spell::ChannelSpellStates,
        actor: ExactActorRef,
        fence: CurrentCharacterItemFence,
    ) -> bool {
        let session = fence.game_session_id;
        !self.source_boss_publishing(session)
            && native_for_move(
                runtime,
                self.active_generation,
                states.is_dead(actor),
                states.has_pending_spell_commit(actor, session),
            )
            .is_some_and(|native| {
                item_move_current(
                    self,
                    runtime,
                    states,
                    actor,
                    fence,
                    native,
                    self.has_pending_quest_callback(session),
                )
            })
            && states.current_cooldown_transport(actor, session, fence.connection_generation.get())
            && self.states.player_trades.physical(session, None)
    }

    /// Check, plan and record one loot without a wait between the check and the record.
    async fn loot_turn(
        &self,
        actor: ExactActorRef,
        (fence, command): (CurrentCharacterItemFence, CommandRef),
        (corpse, entry): (ItemKey, [u8; 16]),
        journal: &ChannelJournal,
        (carried, limit, held): (&Arc<ItemUseInventory>, u64, &Arc<CorpseCopy>),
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
        if !self.may_take_from_corpses(&runtime, states, actor, fence) {
            return Turn::NotFromMemory;
        }
        let (Some(target), Ok(own)) = (
            bound_corpse_for_key(&runtime, corpse)
                .filter(|target| target.item.item_instance_id == held.corpse),
            runtime.read_actor_position(actor),
        ) else {
            return Turn::NotFromMemory;
        };
        let own = own.position();
        if !within_reach(
            ActorPosition {
                x: own.x,
                y: own.y,
                floor: own.floor,
            },
            ActorPosition {
                x: target.position.x,
                y: target.position.y,
                floor: target.position.floor,
            },
        ) {
            return Turn::NotFromMemory;
        }
        let content = Arc::new(CarriedItems(content));
        let Some(request) = loot_request(&content, command, entry, (carried, held)) else {
            return Turn::NotFromMemory;
        };
        let ids = || {
            Some(LootIds {
                transaction: crate::operator_files::uuid_v7().ok()?,
                event: crate::operator_files::uuid_v7().ok()?,
            })
        };
        let Some(ids) = ids() else {
            return Turn::NotFromMemory;
        };
        let facts = LootFacts {
            character: fence.character_id,
            free: journal.corpse_is_free(held.corpse),
            limit,
        };
        let CorpseLoot::Planned(planned) =
            plan_corpse_loot((carried, held), request, facts, &*content, ids)
        else {
            return Turn::NotFromMemory;
        };
        if quest_collections::carries_a_collection(self, &planned.after)
            || !states.item_uses.admit_move(
                &runtime,
                (actor, session),
                &planned.touches(),
                self.owner_ms(),
            )
        {
            return Turn::NotFromMemory;
        }
        let (item, after, left) = planned.into_queued(&fence, self.spell_lane.clone(), content);
        match journal.record_loot(item, (carried, held), (after, left)) {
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

    /// Before the stored contents of `corpse` are shown: what memory knows of it, or `Stored` when
    /// all loot from it is saved.
    pub(in crate::gameplay_transport) async fn remembered_corpse(
        &self,
        corpse: [u8; 16],
    ) -> Remembered<Arc<CorpseCopy>> {
        let Some(journal) = self.states.journal.get() else {
            return Remembered::Stored;
        };
        if let Some(known) = journal.corpse(corpse) {
            return Remembered::Known(known);
        }
        let corpses = [corpse];
        if journal
            .loot_saved(
                Corpses::These(&corpses),
                Instant::now() + SAVED_BEFORE_COMMAND,
            )
            .await
        {
            Remembered::Stored
        } else {
            Remembered::Behind
        }
    }

    /// What `corpse` holds as every player sees it, unsaved loot included. As
    /// `read_corpse_contents`.
    pub(in crate::gameplay_transport) async fn read_shown_corpse(
        &self,
        corpse: [u8; 16],
    ) -> Result<Option<Vec<BackpackEntry>>, ItemTransferError> {
        match self.remembered_corpse(corpse).await {
            Remembered::Known(known) => return Ok(Some(known.entries.clone())),
            Remembered::Stored => {}
            Remembered::Behind => {
                return Err(ItemTransferError::Unavailable(
                    crate::durability::DurabilityError::RootNotReady,
                ));
            }
        }
        let stored = self
            .root
            .read_corpse_contents(self.character, corpse)
            .await?;
        // Somebody may have looted from memory while the read ran.
        Ok(self
            .states
            .journal
            .get()
            .and_then(|journal| journal.corpse(corpse))
            .map_or(stored, |known| Some(known.entries.clone())))
    }
}

/// The TRANSFER that the ordinary route would ask for.
fn loot_request(
    content: &CarriedItems,
    command: CommandRef,
    entry: [u8; 16],
    (carried, held): (&ItemUseInventory, &CorpseCopy),
) -> Option<ItemTransferRequest> {
    let facts =
        |definition: &TypedDefinitionRef| generation_item_facts(&content.0, definition).ok();
    let source = held
        .entries
        .iter()
        .find(|candidate| candidate.item.item_instance_id == entry)?;
    Some(ItemTransferRequest {
        command,
        source_item_instance_id: entry,
        weight_generation_digest: content.generation_digest(),
        destination: ItemTransferDestination::MainBackpack,
        item: facts(&source.item.definition)?,
        backpack: Some(facts(&carried.backpack.as_ref()?.backpack.definition)?),
        content_revision: entry_chest::CONTENT_REVISION.to_owned(),
        ruleset_revision: entry_chest::RULESET_REVISION.to_owned(),
        sim_revision: entry_chest::SIM_REVISION.to_owned(),
    })
}
