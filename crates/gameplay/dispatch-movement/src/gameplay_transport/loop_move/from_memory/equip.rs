//! Equip, unequip and swap of an own item answered from memory (channel memory save design 8.3).
//!
//! The move is planned from what the Character carries and wears in memory, with the rules of the
//! equipment owner. The gear, the list and the effects change under one hold of the Channel, so a
//! step, a swing or a cast sees the gear before the move or after it. The ordinary transaction is
//! written behind the game.
//!
//! A plain item moves here, and an item that runs out by time while it is worn. The clock of such
//! an item starts with the move that puts it on. The move that takes it off saves the last time in
//! its own transaction, and what is left is remembered here until the stored row has it. An item
//! with an imbuement, charges or entries of its own has a clock or a container that the owner
//! settles in the same transaction, and so has an item that burns wherever it is. A talisman or
//! ammunition in the extra slot waits for earlier kills. A move that the owner would refuse is
//! left to it, so it answers in its own words.
//!
//! A hotkey names an item and no place. The copies answer it when its first choice is worn or lies
//! in the main backpack itself, by the same functions as the owner. An item in a carried bag or
//! in the loot pouch, a hand that has to be freed, and a container of the player that takes what
//! the hotkey takes off stay in the stored rows.

use crate::domain::timed_item::TimedValues;
use crate::durability::character_equipment::{
    EquipmentMove as WornMove, EquipmentMoveContent, EquipmentSnapshot, HotkeyPress,
    MovementEquipmentSnapshot, WearFacts, WornMoveIds, plan_worn_move,
};
use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::item_timed_runtime::WornTime;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::item_use::ItemUseInventory;
use crate::foundation::{CommandId, CommandRef, ExactActorRef, GameSessionId};
use crate::gameplay_transport::equipment_move::durable_move;
use crate::gameplay_transport::host::{MovementHost, MovementOwner};
use crate::gameplay_transport::loop_move::from_memory::{CarriedItems, Turn, definition_of};
use crate::gameplay_transport::loop_move::item_move_current;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::qualified_protection_zone;
use oteryn_gameplay_dispatch_core::gameplay_transport::channel_journal::{
    ChannelJournal, NotRecorded,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::UseCommand;
use oteryn_gameplay_dispatch_core::gameplay_transport::equipment_move::native_for_move;
use oteryn_gameplay_dispatch_core::gameplay_transport::hotkey_equip::condition_allows_equip;
use oteryn_gameplay_dispatch_core::gameplay_transport::item_move::{EquipmentMove, LoopMoveResult};
use oteryn_gameplay_dispatch_core::gameplay_transport::item_ref_admission::NativeItemWeights;
use oteryn_gameplay_dispatch_core::gameplay_transport::item_use::from_memory::{
    PLANS, SAVED_WITHIN,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::timed_item_clock::clock_ms;
use oteryn_gameplay_dispatch_core::gameplay_transport::timed_item_content::facts;
use oteryn_gameplay_domain::domain::equipment_policy_abi::policy_registration::Registered;
use oteryn_gameplay_domain::domain::equipment_policy_abi::{
    EquipmentPolicyLookup, QualifiedEquipmentPolicy,
};
use std::sync::Arc;
use tokio::time::Instant;

/// A reward of a kill can depend on this slot.
pub const EXTRA_SLOT: u8 = 10;

/// Copies of one item that one press looks up in the database to know their tiers and times.
pub const TIER_READS: usize = 4;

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

/// What the player asked for.
#[derive(Clone, Copy)]
pub enum Asked<'a> {
    Move(WornMove),
    Hotkey(&'a HotkeyPress),
}

/// What the Character has on it, as one look saw it.
pub struct OnBody<'a> {
    pub carried: &'a Arc<ItemUseInventory>,
    pub worn: &'a Arc<MovementEquipmentSnapshot>,
    /// The move, and the facts of an item that is put on.
    pub chosen: (WornMove, Option<WearFacts>),
}

impl<H: MovementHost> MovementOwner<'_, '_, '_, '_, H> {
    /// One equip or unequip of command 9. `None` leaves it to the owner that reads and writes the
    /// database; nothing has happened then.
    pub async fn equip_carried_from_memory(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        request: EquipmentMove,
    ) -> Option<LoopMoveResult> {
        let request = durable_move(request)?;
        if [request.from_slot, request.to_slot].contains(&Some(EXTRA_SLOT)) {
            return None;
        }
        self.wear_from_memory(actor, command, Asked::Move(request))
            .await
    }

    /// One press of an equipment hotkey, as [`Self::equip_carried_from_memory`]. Its route has
    /// found the slot, and has waited for the clock of the slot.
    pub async fn press_hotkey_from_memory(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        press: &HotkeyPress,
    ) -> Option<LoopMoveResult> {
        if press.slot == EXTRA_SLOT {
            return None;
        }
        self.wear_from_memory(actor, command, Asked::Hotkey(press))
            .await
    }

    pub async fn wear_from_memory(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        asked: Asked<'_>,
    ) -> Option<LoopMoveResult> {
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
            if self.host.carries_a_collection(&carried) {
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
            let chosen = match asked {
                Asked::Move(request) if request.to_slot.is_some() => (
                    request,
                    Some(
                        self.facts_of(journal, &carried, session, request.item)
                            .await?,
                    ),
                ),
                Asked::Move(request) => (request, None),
                Asked::Hotkey(press) => {
                    self.choose(journal, fence, press, (&*carried, worn.equipment()))
                        .await?
                }
            };
            let body = OnBody {
                carried: &carried,
                worn: &worn,
                chosen,
            };
            match self
                .equip_turn(actor, (fence, reference), asked, journal, body)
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

    pub async fn facts_of(
        &self,
        journal: &ChannelJournal,
        carried: &ItemUseInventory,
        session: GameSessionId,
        item: [u8; 16],
    ) -> Option<WearFacts> {
        if let Some(known) = self.states.owner_copies.wear_facts(session, item) {
            return Some(known);
        }
        // Its row may still have the time from before an unsaved wear, also that of the player who
        // dropped it.
        let native = self.active_generation?.native_gameplay()?;
        if NativeItemWeights(native)
            .full_timed_values(definition_of(carried, item)?)
            .is_some()
            && journal.unsaved_items().contains(&item)
        {
            return None;
        }
        self.root
            .observe_wear_facts(*self.world_id.as_bytes(), item)
            .await
            .ok()?
    }

    /// What `press` does to the gear of the copies. The plan refuses an item that does not lie in
    /// the main backpack itself. Of what runs out, a copy that was used before comes first, as its
    /// owner chooses.
    pub async fn choose(
        &self,
        journal: &ChannelJournal,
        fence: CurrentCharacterItemFence,
        press: &HotkeyPress,
        (carried, worn): (&ItemUseInventory, &EquipmentSnapshot),
    ) -> Option<(WornMove, Option<WearFacts>)> {
        let session = fence.game_session_id;
        if let Some(item) = press.worn_match(worn) {
            let backpack = carried.backpack.as_ref()?.backpack.item_instance_id;
            if press.carried {
                let settings = self.known_loot_settings(self.channel_id, fence).await?;
                if !press.returns_to(&settings, backpack) {
                    return None;
                }
            }
            let request = WornMove {
                item,
                from_slot: Some(press.slot),
                to_slot: None,
            };
            return Some((request, None));
        }
        let native = self.active_generation?.native_gameplay()?;
        let full = NativeItemWeights(native)
            .full_timed_values(&press.definition)
            .and_then(TimedValues::remaining_ms);
        let copies = press.carried_matches(carried);
        if full.is_some() && copies.len() > TIER_READS {
            return None;
        }
        let mut unused = None;
        for item in copies.into_iter().take(TIER_READS) {
            let facts = self.facts_of(journal, carried, session, item).await?;
            if press.upgrade_tier.is_some_and(|tier| tier != facts.tier) {
                continue;
            }
            let request = WornMove {
                item,
                from_slot: None,
                to_slot: Some(press.slot),
            };
            let chosen = (request, Some(facts));
            if full.is_none_or(|full| facts.time.is_some_and(|left| left < full)) {
                return Some(chosen);
            }
            unused.get_or_insert(chosen);
        }
        unused
    }

    /// Check, plan, record and wear, without a wait between the check and the record.
    pub async fn equip_turn(
        &self,
        actor: ExactActorRef,
        (fence, command): (CurrentCharacterItemFence, CommandRef),
        asked: Asked<'_>,
        journal: &ChannelJournal,
        body: OnBody<'_>,
    ) -> Turn {
        let session = fence.game_session_id;
        let OnBody {
            carried,
            worn,
            chosen,
        } = body;
        let press = match asked {
            Asked::Move(_) => None,
            Asked::Hotkey(press) => Some(press),
        };
        let Some(content) = self
            .active_generation
            .and_then(crate::content::ActiveGeneration::shared_native_gameplay)
        else {
            return Turn::NotFromMemory;
        };
        let (mut runtime, mut spell_states) = self.runtime_with_spell_states().await;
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
            self.host.has_pending_quest_callback(session),
        );
        if !current
            || self.host.source_boss_publishing(session)
            // The save finds the gear at the revision that the moves before it leave.
            || journal.changes_gear(session) && !self.states.owner_copies.owes_worn(session)
            // A paid shot compares the gear it was planned from.
            || self.states.attack.lock().await.shot_in_flight(actor)
            || !self.knows_proficiencies(session)
        {
            return Turn::NotFromMemory;
        }
        // Fear stops a hotkey, and so does any trade.
        if press.is_some()
            && !(condition_allows_equip(&runtime, actor, session, self.owner_now().get())
                && self.states.player_trades.physical_service(session))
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
            Some((
                u64::from(facts.level),
                self.host.vocation_key(facts.vocation),
            ))
        };
        let ids = || {
            Some(WornMoveIds {
                session: *session.as_bytes(),
                transaction: crate::operator_files::uuid_v7().ok()?,
                event: crate::operator_files::uuid_v7().ok()?,
            })
        };
        let content = Arc::new(CarriedItems(content));
        let gear = (&**carried, worn.equipment());
        let Some(planned) = plan_worn_move(gear, &*content, chosen, level, ids) else {
            return Turn::NotFromMemory;
        };
        let moved = planned.moved();
        let definition = |item: [u8; 16]| {
            carried
                .equipment
                .iter()
                .find(|worn| worn.item_instance_id == item)
                .map(|worn| &worn.definition)
                .or_else(|| definition_of(carried, item))
        };
        let runs_out = |item: &[u8; 16]| {
            definition(*item).is_some_and(|definition| {
                // The plan has refused what has charges.
                content.full_timed_values(definition).is_some()
            })
        };
        let left_to_its_owner = |item: &[u8; 16]| {
            definition(*item).is_none_or(|definition| {
                definition.production_key
                    == oteryn_gameplay_dispatch_movement::gameplay_transport::equipment_move::noxious_claw()
                    || content.changes_with_time(definition) && !runs_out(item)
            }) || worn.imbuements().iter().any(|row| row.item == *item)
                || !self.states.player_trades.physical(session, Some(*item))
        };
        if moved.iter().any(left_to_its_owner) {
            return Turn::NotFromMemory;
        }
        // Nobody marks or ends a wear until the move is in the list.
        let clocks = if moved.iter().any(runs_out) {
            match self.states.timed_items.sessions.try_lock() {
                Ok(clocks) => Some(clocks),
                Err(_) => return Turn::NotFromMemory,
            }
        } else {
            None
        };
        let now = clock_ms(self);
        let mut last = None;
        let mut left = None;
        if let Some(item) = planned.taken_off().filter(runs_out) {
            let lane = clocks
                .as_ref()
                .and_then(|clocks| clocks.get(&session)?.items.get(&item));
            // An item that has ended is for the clock, which changes or burns it.
            let (Some((elapsed_ms, rest)), Some((definition, _))) = (
                lane.and_then(|lane| lane.last_wear(now)),
                definition(item).and_then(|definition| facts(native, definition)),
            ) else {
                return Turn::NotFromMemory;
            };
            last = Some(WornTime {
                transaction: planned.transaction(),
                item,
                definition,
                elapsed_ms,
            });
            left = Some((item, rest));
        }
        let starts = planned
            .put_on()
            .filter(runs_out)
            .map(|_| planned.transaction());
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
            .admit_move(&runtime, (actor, session), &moved, self.host.owner_ms())
        {
            return Turn::NotFromMemory;
        }
        if left.is_some() {
            // What the item gave until now, as the clock settles it before a stored move.
            let safe = qualified_protection_zone(&mut runtime, self.movement_cells(), actor);
            if let Some(state) = states.get_mut(&runtime, actor, session) {
                state.settle_equipped_wear(now, safe != Some(false));
            }
        }
        let (entry, tree) = planned.into_queued(&fence, command, press, last, content);
        let copies = &self.states.owner_copies;
        match copies.equip(worn, &after, (&moved, left), || {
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
        if let Some(mut clocks) = clocks {
            if let Some((item, _)) = left
                && let Some(clock) = clocks.get_mut(&session)
            {
                clock.items.remove(&item);
            }
            if let Some(transaction) = starts {
                self.root.observe_equipment_placement(transaction);
            }
        }
        states
            .item_uses
            .moved(actor, session, command.command_id().get());
        copies.keep_after_command(session);
        drop(spell_states);
        let shown = self
            .host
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
    pub fn knows_proficiencies(&self, session: GameSessionId) -> bool {
        self.proficiency_catalogue.is_none()
            || self
                .states
                .proficiencies
                .lock()
                .is_ok_and(|sessions| sessions.contains_key(&session))
    }
}
