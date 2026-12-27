//! Potions, food and fluids answered from memory (channel memory save design 8.3, step 3).
//!
//! The use is planned from the copy of what the Character carries, checked against the live
//! actor, and put into the list of the Channel as one entry. The player sees the result at once;
//! the ordinary transaction with all its guards is written behind the game. No statement runs
//! while the player waits, except the one read that fills the copy after a login or after an
//! action that committed by itself.
//!
//! Only a use whose result is fully known here is answered. Every other use is left to its owner
//! and its transaction: condition potions, concoctions, scrolls, quest items, a poisonous drink,
//! a splash on the ground, and every potion in the Tibiadrome, which keeps the potion.
use super::*;
use crate::durability::item_queue::QueuedItem;
use crate::gameplay_transport::channel_journal::{ChannelJournal, NotRecorded};
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::item_use::SAVED_BEFORE_COMMAND;
use oteryn_protocol_oteryn::world_object::PotionUtterance;
use tokio::time::Instant;

pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::item_use::from_memory::QuickLooted;
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::item_use::from_memory::{PLANS, SAVED_WITHIN, entry_of};

pub use oteryn_gameplay_dispatch_core::gameplay_transport::item_use::from_memory::Remembered;

pub use oteryn_gameplay_dispatch_core::gameplay_transport::item_use::from_memory::StoredItems;
use oteryn_gameplay_dispatch_items::gameplay_transport::item_use::from_memory::{
    Class, Outcome, Turn, class_of, plan_fluid, plan_use, refused,
};
pub use oteryn_gameplay_dispatch_items::gameplay_transport::item_use::from_memory::{CarriedUse};
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_items::gameplay_transport::item_use::from_memory::{rune_charge};

impl ComposedFreshAdmission<'_, '_, '_> {
    /// Before a command reads or writes stored items of this session: everything the player was
    /// shown is saved, and the copy goes, because the owner may change what it holds. From here to
    /// the end of the command its shots are paid by transaction.
    pub(in crate::gameplay_transport) async fn save_before_stored_items(
        &self,
        fence: &CurrentCharacterItemFence,
    ) -> StoredItems {
        if !self.read_used_weapons(fence).await {
            return StoredItems::Behind;
        }
        // First the gate, then the save: no shot comes between the two. The command may take the
        // worn weapon out of the equipment, and the store finds the charges of its swings only on
        // a worn or carried item. So they are recorded before the gate closes, or nothing moves.
        if let Some((journal, session)) = self.journal_of(fence) {
            let charges = &self.states.timed_items.weapon_charges;
            // A swing that already looked at the gate ends before the count is taken.
            let _no_swing = if self.wears_charged_weapon(session.game_session) {
                Some(self.runtime.lock().await)
            } else {
                None
            };
            if !charges.record_before_command(fence, journal) {
                return StoredItems::Behind;
            }
            // What a kill reads of this Character may change with the command.
            self.states.kill_copies.forget(session.game_session);
            self.states
                .owner_copies
                .forget_loot_settings(session.game_session);
        } else if !self.write_charges_before_command(fence).await {
            return StoredItems::Behind;
        }
        let stored = self.save_before_a_stored_read(fence).await;
        if matches!(stored, StoredItems::Saved) {
            self.states.owner_copies.shots_saved(fence.game_session_id);
        }
        // Crystal turns the weapon at its last hit. Here the clock does it a moment later, and the
        // command waits for that.
        if self.waits_for_an_empty_weapon(fence) {
            return StoredItems::Behind;
        }
        stored
    }

    /// The command that [`Self::save_before_stored_items`] let begin is over.
    pub(in crate::gameplay_transport) fn end_stored_command(&self, session: GameSessionId) {
        if let Some(journal) = self.states.journal.get() {
            // A command that was answered from memory changed nothing that a kill reads.
            if journal.end_command(session) {
                self.states.kill_copies.forget(session);
            }
        }
        self.states.timed_items.weapon_charges.end_command(session);
    }

    pub(in crate::gameplay_transport) async fn use_carried_from_memory(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        source: CarriedUse,
    ) -> Option<UseOutcome> {
        self.items()
            .use_carried_from_memory(actor, command, source)
            .await
    }

    /// Check, plan, record and apply one use, without a wait between the first check and the
    /// effect: another action sees either nothing or all of it.
    pub(in crate::gameplay_transport) async fn use_turn(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        (fence, source): (CurrentCharacterItemFence, CarriedUse),
        (journal, carried): (&ChannelJournal, &Arc<ItemUseInventory>),
        admitted: &mut bool,
    ) -> Turn {
        let session = command.game_session_id;
        let (runtime, mut states) = self.runtime_with_spell_states().await;
        let states = &mut *states;
        let Some(index) =
            super::super::item_ref_admission::pinned_index(&runtime, self.active_generation)
        else {
            return Turn::NotFromMemory;
        };
        if !super::super::composed_admission::current_item_actor(&runtime, states, actor, fence) {
            return Turn::NotFromMemory;
        }
        let Some(native) = self
            .active_generation
            .and_then(ActiveGeneration::native_gameplay)
        else {
            return Turn::NotFromMemory;
        };
        let Some(gate) = states.item_uses.gate(&runtime, actor, session) else {
            return Turn::NotFromMemory;
        };
        let (item, equipped) = match source {
            CarriedUse::Item(ItemKey::Instance(id))
            | CarriedUse::Pour(ItemKey::Instance(id), _) => match entry_of(carried, id) {
                Some(item) => (item, false),
                None => return Turn::NotFromMemory,
            },
            CarriedUse::Definition(wanted) => {
                let Some((key, revision)) = index.definition_at(wanted) else {
                    return Turn::NotFromMemory;
                };
                let definition = TypedDefinitionRef {
                    family: "Item".to_owned(),
                    production_key: key.to_owned(),
                    revision_ref: revision.to_owned(),
                };
                match carried.first_use_source(&definition, &gate.unspendable) {
                    Ok(found) => found,
                    // The copy is all that the Character carries, so the last one is gone.
                    Err(HotkeyRefusal::NothingFound)
                        if record(native, &definition)
                            .and_then(|record| class_of(record, &definition, None))
                            .is_some() =>
                    {
                        return refused(UseDisposition::NothingToUse);
                    }
                    Err(_) => return Turn::NotFromMemory,
                }
            }
            CarriedUse::Item(_) | CarriedUse::Pour(..) | CarriedUse::Gone => {
                return Turn::NotFromMemory;
            }
        };
        let Some(record) = record(native, &item.definition) else {
            return Turn::NotFromMemory;
        };
        let fluid = carried.fluids.get(&item.item_instance_id).copied();
        let pour = match source {
            CarriedUse::Pour(_, ItemKey::Instance(target)) => {
                let Some(target) = entry_of(carried, target) else {
                    return Turn::NotFromMemory;
                };
                Some(target)
            }
            _ => None,
        };
        let now = self.owner_ms();
        let bonus = self.states.potion_bonuses.known(Instant::now());
        let class = if let Some(target) = pour {
            let vessel = |record: Option<&ItemProfileRecord>| {
                record.is_some_and(|record| {
                    matches!(record.semantics.fluid, ReferenceItemField::Known(_))
                })
            };
            if !vessel(Some(record)) || !vessel(self::record(native, &target.definition)) {
                return Turn::NotFromMemory;
            }
            Class::Fluid(fluid.unwrap_or(0))
        } else {
            let Some(class) = class_of(record, &item.definition, fluid) else {
                return Turn::NotFromMemory;
            };
            if equipped && matches!(class, Class::Fluid(_))
                || matches!(class, Class::Potion(_))
                    && (bonus.is_none() || runtime.is_tibiadrome(actor))
            {
                return Turn::NotFromMemory;
            }
            class
        };
        if equipped && self.states.owner_copies.owes_worn(session) {
            // Its save and that of an equip would both move the revision that memory gave the
            // gear. The owner saves the equip first.
            return Turn::NotFromMemory;
        }

        // This use is answered here from now on.
        if states.is_dead(actor) || !states.spell_idle(&runtime, actor, session) {
            return refused(UseDisposition::Rejected);
        }
        if !*admitted {
            let Some(gate) = states.item_uses.gate(&runtime, actor, session) else {
                return refused(UseDisposition::Rejected);
            };
            if let Err(disposition) = gate.admit(command.command_id, now) {
                return refused(disposition);
            }
            *admitted = true;
        }
        let trades = &self.states.player_trades;
        if !trades.physical(session, Some(item.item_instance_id))
            || pour.is_some_and(|target| !trades.physical(session, Some(target.item_instance_id)))
        {
            return refused(UseDisposition::Rejected);
        }
        let planned = match class {
            Class::Fluid(fluid) => plan_fluid(command, fence, carried, (item, fluid), pour),
            Class::Food(effect) => plan_use(
                command,
                carried,
                (item, equipped),
                runtime.is_tibiadrome(actor),
                ItemUseFlaskPlan::None,
                Outcome::Use {
                    kind: ItemUseKind::Food,
                    effect,
                    vintage: false,
                    supply: None,
                },
            ),
            Class::Potion(potion) => flask_plan(native, carried, item, &potion.empty_flask)
                .and_then(|flask| {
                    plan_use(
                        command,
                        carried,
                        (item, equipped),
                        runtime.is_tibiadrome(actor),
                        flask,
                        Outcome::Use {
                            kind: ItemUseKind::Potion,
                            effect: Effect::Potion {
                                restores: potion.restores.clone(),
                                percent: if bonus.is_some_and(|bonus| bonus.colours) {
                                    110
                                } else {
                                    100
                                },
                            },
                            vintage: bonus.is_some_and(|bonus| bonus.vintage),
                            supply: Some(item.definition.clone()),
                        },
                    )
                }),
        };
        let planned = match planned {
            Ok(planned) => planned,
            Err(disposition) => return refused(disposition),
        };

        // PREPARE (ITEM-USE-0 §5): requirements, then FULL, then the cooldown.
        if let Outcome::Use { effect, .. } = &planned.outcome {
            let Some(state) = states.get(&runtime, actor, session) else {
                return refused(UseDisposition::Rejected);
            };
            if !requirements_met(&record.semantics.use_requirements, state.character_facts()) {
                return refused(UseDisposition::RequirementNotMet);
            }
            if let Effect::Food { seconds, .. } = effect
                && eat_food(&mut state.clone(), *seconds, now).is_err()
            {
                return refused(UseDisposition::Full);
            }
        }
        let Some(gate) = states.item_uses.gate(&runtime, actor, session) else {
            return refused(UseDisposition::Rejected);
        };
        if planned
            .touches
            .iter()
            .any(|item| gate.unspendable.contains(item))
        {
            return refused(UseDisposition::StaleState);
        }
        let ready = (gate.food_ready_ms, gate.potion_ready_ms);
        let started = match &planned.outcome {
            Outcome::Use { kind, .. } => gate.start(*kind, now),
            Outcome::Drink(..) | Outcome::Pour => gate.start_drink(now),
        };
        if let Err(disposition) = started {
            return refused(disposition);
        }
        let mut entry = QueuedItem::new(planned.id, &fence, planned.touches, planned.write);
        if planned.worn {
            entry = entry.changing_equipment();
        }
        if let Err(error) = journal.record_item(entry, carried, planned.after) {
            // Nothing happened, so nothing has a cooldown.
            (gate.food_ready_ms, gate.potion_ready_ms) = ready;
            gate.in_flight_since_ms = None;
            return match error {
                NotRecorded::Differs => Turn::Again,
                NotRecorded::Frozen => Turn::Frozen,
                NotRecorded::Off
                | NotRecorded::Brake
                | NotRecorded::Held
                | NotRecorded::Full
                | NotRecorded::Ended
                | NotRecorded::Closed => refused(UseDisposition::Rejected),
            };
        }
        gate.settle(command.command_id, UseDisposition::Committed, &[]);
        if !planned.worn {
            // Something carried is not what the next step, swing or cast reads.
            self.states.owner_copies.keep_after_command(session);
        }
        let utterance = matches!(
            planned.outcome,
            Outcome::Use {
                kind: ItemUseKind::Potion,
                ..
            }
        )
        .then_some(PotionUtterance::Restore);
        gate.last_utterance = utterance;
        match planned.outcome {
            Outcome::Use {
                effect,
                vintage,
                supply,
                ..
            } => {
                if let Some(definition) = &supply {
                    states.analyser.supply(actor, session, definition, 1);
                }
                apply_effect(
                    &runtime,
                    states,
                    actor,
                    session,
                    command.command_id,
                    (&effect, vintage),
                    now,
                );
                if let Effect::Food {
                    speech: Some(speech),
                    ..
                } = effect
                {
                    self.states
                        .chat
                        .publish_quest_speech(&runtime, actor, session, speech);
                }
            }
            Outcome::Drink(definition, effect) => {
                self.apply_drink_effect(&runtime, states, actor, command, &definition, effect);
            }
            Outcome::Pour => {}
        }
        Turn::Answered((UseDisposition::Committed, utterance))
    }

    pub(in crate::gameplay_transport) async fn refresh_potion_bonuses(&self) {
        self.items().refresh_potion_bonuses().await;
    }
}
