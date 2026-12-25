//! Equip, unequip and swap of an own item answered from memory (channel memory save design 8.3).
//!
//! The move is planned from what the Character carries and wears in memory, with the rules of the
//! equipment owner. The gear, the list and the effects change under one hold of the Channel, so a
//! step, a swing or a cast sees the gear before the move or after it. The ordinary transaction is
//! written behind the game.
//!
//! Only a plain item moves here. An item with an imbuement, a time, charges or entries of its own
//! has a clock or a container that the owner settles in the same transaction. A talisman or
//! ammunition in the extra slot waits for earlier kills. A move that the owner would refuse is
//! left to it, so it answers in its own words, and so does a hotkey: which item it takes and
//! where it comes from is decided in the stored rows.
use super::*;
use crate::durability::character_equipment::{
    EquipmentMove as WornMove, EquipmentMoveContent, MovementEquipmentSnapshot, WearFacts,
    plan_worn_move,
};
use crate::gameplay_transport::equipment_move::durable_move;
use crate::gameplay_transport::item_move::EquipmentMove;
use crate::gameplay_transport::spell_character_facts::vocation_key;
use oteryn_gameplay_domain::domain::equipment_policy_abi::{
    EquipmentPolicyLookup, QualifiedEquipmentPolicy, policy_registration::Registered,
};

/// A reward of a kill can depend on this slot.
const EXTRA_SLOT: u8 = 10;
/// Putting this ring on hurts, and its receipt says so once.
const HURTS_ITS_WEARER: &str = "oteryn:item.tibia.i9393";

impl Registered for CarriedItems {}

impl EquipmentPolicyLookup for CarriedItems {
    fn source_digest(&self) -> [u8; 32] {
        self.rules().source_digest()
    }
    fn equipment_policy(&self, key: &str, revision: &str) -> Option<QualifiedEquipmentPolicy> {
        self.rules().equipment_policy(key, revision)
    }
    fn worn_equipment_policy(&self, key: &str, revision: &str) -> Option<QualifiedEquipmentPolicy> {
        self.rules().worn_equipment_policy(key, revision)
    }
}

impl EquipmentMoveContent for CarriedItems {
    fn full_timed_values(
        &self,
        definition: &TypedDefinitionRef,
    ) -> Option<crate::domain::timed_item::TimedValues> {
        self.rules().full_timed_values(definition)
    }
    fn is_plain_item(&self, key: &str, revision: &str) -> bool {
        self.rules().is_plain_item(key, revision)
    }
    fn is_quiver_item(&self, key: &str, revision: &str) -> bool {
        self.rules().is_quiver_item(key, revision)
    }
    fn is_ammunition_item(&self, key: &str, revision: &str) -> bool {
        self.rules().is_ammunition_item(key, revision)
    }
    fn is_timed_item(&self, key: &str, revision: &str) -> bool {
        self.rules().is_timed_item(key, revision)
    }
    fn supports_absolute_deadline(&self, key: &str, revision: &str) -> bool {
        self.rules().supports_absolute_deadline(key, revision)
    }
    fn equipment_stack_class(
        &self,
        key: &str,
        revision: &str,
    ) -> crate::durability::item_transfer::ItemStackClass {
        self.rules().equipment_stack_class(key, revision)
    }
}

/// What the Character has on it, as one look saw it.
struct OnBody<'a> {
    carried: &'a Arc<ItemUseInventory>,
    worn: &'a Arc<MovementEquipmentSnapshot>,
    /// Of an item that is put on.
    facts: Option<WearFacts>,
}

impl ComposedFreshAdmission<'_, '_, '_> {
    /// One equip or unequip of command 9. `None` leaves it to the owner that reads and writes the
    /// database; nothing has happened then.
    pub(in crate::gameplay_transport) async fn equip_carried_from_memory(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        request: EquipmentMove,
    ) -> Option<LoopMoveResult> {
        let request = durable_move(request)?;
        if [request.from_slot, request.to_slot].contains(&Some(EXTRA_SLOT)) {
            return None;
        }
        let session = command.game_session_id;
        let fence = command
            .item_fence
            .filter(|fence| fence.game_session_id == session)?;
        let reference = CommandRef::new(session, CommandId::new(command.command_id).ok()?);
        let (journal, saved) = self.journal_of(&fence)?;
        let deadline = Instant::now() + SAVED_WITHIN;
        for _ in 0..PLANS {
            if self.repeats_move_from_memory(actor, command).await {
                return Some(LoopMoveResult::Committed);
            }
            // An earlier move is stored and its effects are not read yet.
            if self
                .states
                .timed_items
                .sessions
                .lock()
                .await
                .get(&session)
                .is_some_and(|clock| clock.equipment_move_refresh_pending)
            {
                return None;
            }
            let carried = self.carried_copy(journal, saved, fence).await?;
            if quest_collections::carries_a_collection(self, &carried) {
                return None;
            }
            let copies = &self.states.owner_copies;
            let held = || copies.worn(session).filter(|worn| *worn.fence() == fence);
            let worn = match held() {
                Some(worn) => worn,
                None => {
                    self.read_movement_equipment(actor, session).await?;
                    held()?
                }
            };
            let facts = match (request.to_slot, copies.wear_facts(session, request.item)) {
                (None, _) => None,
                (Some(_), Some(known)) => Some(known),
                (Some(_), None) => Some(
                    self.root
                        .observe_wear_facts(*self.world_id.as_bytes(), request.item)
                        .await
                        .ok()??,
                ),
            };
            let body = OnBody {
                carried: &carried,
                worn: &worn,
                facts,
            };
            match self
                .equip_turn(actor, (fence, reference), request, journal, body)
                .await
            {
                Turn::Answered(known) => return Some(known),
                Turn::NotFromMemory => return None,
                Turn::Again => {}
                Turn::Frozen => {
                    tokio::time::timeout_at(deadline, journal.thawed(&[saved]))
                        .await
                        .ok()?;
                }
            }
        }
        None
    }

    /// Check, plan, record and wear, without a wait between the check and the record.
    async fn equip_turn(
        &self,
        actor: ExactActorRef,
        (fence, command): (CurrentCharacterItemFence, CommandRef),
        request: WornMove,
        journal: &ChannelJournal,
        body: OnBody<'_>,
    ) -> Turn {
        let session = fence.game_session_id;
        let OnBody {
            carried,
            worn,
            facts,
        } = body;
        let Some(content) = self
            .active_generation
            .and_then(crate::content::ActiveGeneration::shared_native_gameplay)
        else {
            return Turn::NotFromMemory;
        };
        let (runtime, mut spell_states) = self.runtime_with_spell_states().await;
        let states = &mut *spell_states;
        let Some(native) = native_for_move(
            &runtime,
            self.active_generation,
            states.is_dead(actor),
            states.has_pending_spell_commit(actor, session),
        ) else {
            return Turn::NotFromMemory;
        };
        let current = item_move_current(
            self,
            &runtime,
            states,
            actor,
            fence,
            native,
            self.has_pending_quest_callback(session),
        );
        if !current
            || self.source_boss_publishing(session)
            // The save finds the gear at the revision that the moves before it leave.
            || journal.changes_gear(session) && !self.states.owner_copies.owes_worn(session)
            // A paid shot compares the gear it was planned from.
            || self.states.attack.lock().await.shot_in_flight(actor)
            || !self.knows_proficiencies(session)
        {
            return Turn::NotFromMemory;
        }
        let level = || {
            // The save finds the level from before a level that is not saved. Other unsaved
            // experience changes nothing: the level is the one that the store has.
            if journal.owes_level(session) {
                return None;
            }
            let facts = states.get(&runtime, actor, session)?.character_facts();
            Some((u64::from(facts.level), vocation_key(facts.vocation)))
        };
        let ids = || {
            Some((
                crate::operator_files::uuid_v7().ok()?,
                crate::operator_files::uuid_v7().ok()?,
            ))
        };
        let content = Arc::new(CarriedItems(content));
        let gear = (&**carried, worn.equipment());
        let Some(planned) = plan_worn_move(gear, &*content, (request, facts), level, ids) else {
            return Turn::NotFromMemory;
        };
        let moved = planned.moved();
        let left_to_its_owner = |item: &[u8; 16]| {
            let definition = carried
                .equipment
                .iter()
                .find(|worn| worn.item_instance_id == *item)
                .map(|worn| &worn.definition)
                .or_else(|| definition_of(carried, *item));
            definition.is_none_or(|definition| {
                definition.production_key == HURTS_ITS_WEARER
                    || content.changes_with_time(definition)
            }) || worn.imbuements().iter().any(|row| row.item == *item)
                || !self.states.player_trades.physical(session, Some(*item))
        };
        if moved.iter().any(left_to_its_owner) {
            return Turn::NotFromMemory;
        }
        let after = planned.worn.clone();
        let Ok(effects) = self.project_equipment_effects(
            session,
            after.clone(),
            native,
            worn.imbuements().to_vec(),
        ) else {
            return Turn::NotFromMemory;
        };
        if !states
            .item_uses
            .admit_move(&runtime, (actor, session), &moved, self.owner_ms())
        {
            return Turn::NotFromMemory;
        }
        let (entry, tree) = planned.into_queued(&fence, command, content);
        let copies = &self.states.owner_copies;
        match copies.equip(worn, &after, &moved, || {
            journal.record_item(entry, carried, tree)
        }) {
            Some(Ok(())) => {}
            None | Some(Err(NotRecorded::Differs)) => return Turn::Again,
            Some(Err(NotRecorded::Frozen)) => return Turn::Frozen,
            Some(Err(
                NotRecorded::Off
                | NotRecorded::Brake
                | NotRecorded::Held
                | NotRecorded::Full
                | NotRecorded::Ended
                | NotRecorded::Closed,
            )) => return Turn::NotFromMemory,
        }
        states
            .item_uses
            .moved(actor, session, command.command_id().get());
        copies.keep_after_command(session);
        drop(spell_states);
        let shown = self
            .install_admission_suppressions(&runtime, actor, session, Some(effects))
            .await;
        // ATTACK-2: as after a stored move.
        self.states
            .attack
            .lock()
            .await
            .forget_weapon(actor, session);
        drop(runtime);
        if shown.is_none() {
            // The next beat of the clock reads the gear and its effects.
            self.states
                .timed_items
                .sessions
                .lock()
                .await
                .entry(session)
                .or_default()
                .equipment_move_refresh_pending = true;
        }
        // Whatever writes worn rows waits for this save.
        journal.save_early();
        Turn::Answered(LoopMoveResult::Committed)
    }

    /// The tracks of the session are loaded, so a weapon without one has none.
    fn knows_proficiencies(&self, session: crate::foundation::GameSessionId) -> bool {
        self.proficiency_catalogue.is_none()
            || self
                .states
                .proficiencies
                .lock()
                .is_ok_and(|sessions| sessions.contains_key(&session))
    }
}
