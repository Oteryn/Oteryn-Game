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
use crate::durability::channel_batch::SaveSession;
use crate::durability::item_queue::{QueuedItem, QueuedItemWrite};
use crate::durability::item_use::queued::{QueuedFluid, QueuedUse};
use crate::gameplay_transport::channel_journal::{ChannelJournal, NotRecorded};
use crate::gameplay_transport::item_view::{
    InventoryItems, SessionItemView, ViewItem, appearance_of, inventory_from_backpack,
};
use oteryn_protocol_oteryn::item_view::{EquipmentSlot, wire_slot};
use oteryn_protocol_oteryn::world_object::PotionUtterance;
use std::sync::{Mutex, PoisonError};
use tokio::time::Instant;

/// How often one use is planned again because the carried items moved under it.
pub(in crate::gameplay_transport) const PLANS: usize = 4;
/// How long an action waits for the save of the actions before it. As one attempt of a save.
pub(in crate::gameplay_transport) const SAVED_WITHIN: Duration = Duration::from_secs(5);
/// The same for a command that needs the stored items. It leaves the command time of its own
/// window (`COMMAND_HOLDER_WINDOW`), and a save that is due takes far less.
pub(in crate::gameplay_transport) const SAVED_BEFORE_COMMAND: Duration = Duration::from_millis(600);
/// How long the world bonuses of potions stand, and when they are too old to be used.
const BONUS_FRESH: Duration = Duration::from_secs(30);
const BONUS_LIMIT: Duration = Duration::from_secs(120);
/// How many moves of one actor memory answers in a second. A stored move takes a commit, so
/// nobody ever made more; without a bound one player could fill the list of the Channel.
const MOVES_PER_SECOND: usize = 10;

/// A USE of something carried, as the route resolved it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CarriedUse {
    /// The item that a handle names.
    Item(ItemKey),
    /// The first item of a kind.
    Definition(NonZeroU32),
    /// From one carried vessel into another.
    Pour(ItemKey, ItemKey),
    /// The handle names nothing any more. Only a repeated command is answered.
    Gone,
}

/// What memory knows of the shown inventory.
#[derive(Debug)]
pub enum Remembered<T> {
    Known(T),
    /// Memory has no copy, and everything is saved: the stored rows are right.
    Stored,
    /// Something is not saved yet, so the stored rows are behind.
    Behind,
}

/// What memory knows of a Quick Loot command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::gameplay_transport) enum QuickLooted {
    New,
    /// It went to its transaction. Only the receipt tells whether that committed.
    Stored,
    /// The result that the player got.
    Answered(Vec<u8>),
}

/// Whether an owner may read and write the stored items of a session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoredItems {
    /// This session has no list: every action was written at once.
    NothingRemembered,
    /// Everything is saved, and memory holds no copy any more.
    Saved,
    /// The save is late. The command is refused, and nothing has happened.
    Behind,
}

#[derive(Debug, Clone, Copy)]
struct Bonus {
    read: Instant,
    vintage: bool,
    colours: bool,
}

/// The world bonuses of potions on this Channel. A leaf lock.
#[derive(Debug, Default)]
pub(in crate::gameplay_transport) struct PotionBonuses(Mutex<(Option<Instant>, Option<Bonus>)>);

impl PotionBonuses {
    fn known(&self, now: Instant) -> Option<Bonus> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .1
            .filter(|bonus| now.saturating_duration_since(bonus.read) < BONUS_LIMIT)
    }

    /// True for the one caller that reads them now.
    fn claim(&self, now: Instant) -> bool {
        let mut state = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let due = state
            .0
            .is_none_or(|asked| now.saturating_duration_since(asked) >= BONUS_FRESH);
        if due {
            state.0 = Some(now);
        }
        due
    }

    fn keep(&self, bonus: Bonus) {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).1 = Some(bonus);
    }
}

impl ItemUseGates {
    pub(in crate::gameplay_transport) fn last_move(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Option<u64> {
        self.0
            .iter()
            .find(|(present, held, _)| *present == actor && *held == session)
            .and_then(|(_, _, gate)| gate.last_move)
    }

    /// The command of a rune that memory cast, so that its repeat gets the same answer.
    pub(in crate::gameplay_transport) fn rune_used(
        &mut self,
        runtime: &ChannelRuntimeV1,
        (actor, session): (ExactActorRef, GameSessionId),
        command: u64,
    ) {
        if let Some(gate) = self.gate(runtime, actor, session) {
            gate.last = Some((command, UseDisposition::Committed));
            gate.last_utterance = None;
        }
    }

    /// Whether memory may answer a move of `items` now. An item of a use whose commit is unknown
    /// stays with the owners, and so does a move above the rate.
    pub(in crate::gameplay_transport) fn admit_move(
        &mut self,
        runtime: &ChannelRuntimeV1,
        (actor, session): (ExactActorRef, GameSessionId),
        items: &[[u8; 16]],
        now_ms: u64,
    ) -> bool {
        let Some(gate) = self.gate(runtime, actor, session) else {
            return false;
        };
        gate.moves_ms
            .retain(|moved| now_ms.saturating_sub(*moved) < 1_000);
        if gate.moves_ms.len() >= MOVES_PER_SECOND
            || items.iter().any(|item| gate.unspendable.contains(item))
        {
            return false;
        }
        gate.moves_ms.push(now_ms);
        true
    }

    /// What memory knows of the Quick Loot `command`, if it is the last one.
    pub(in crate::gameplay_transport) fn quick_looted(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        command: u64,
    ) -> QuickLooted {
        let last = self
            .0
            .iter()
            .find(|(present, held, _)| *present == actor && *held == session)
            .and_then(|(_, _, gate)| gate.last_quick_loot.as_ref());
        match last {
            Some((last, Some(result))) if *last == command => QuickLooted::Answered(result.clone()),
            Some((last, None)) if *last == command => QuickLooted::Stored,
            _ => QuickLooted::New,
        }
    }

    /// Keep the result of `command`, or with `None` that its transaction answers it.
    pub(in crate::gameplay_transport) fn keep_quick_loot(
        &mut self,
        runtime: &ChannelRuntimeV1,
        (actor, session): (ExactActorRef, GameSessionId),
        command: u64,
        result: Option<Vec<u8>>,
    ) {
        if let Some(gate) = self.gate(runtime, actor, session) {
            gate.last_quick_loot = Some((command, result));
        }
    }

    pub(in crate::gameplay_transport) fn moved(
        &mut self,
        actor: ExactActorRef,
        session: GameSessionId,
        command: u64,
    ) {
        if let Some((_, _, gate)) = self
            .0
            .iter_mut()
            .find(|(present, held, _)| *present == actor && *held == session)
        {
            gate.last_move = Some(command);
        }
    }
}

type Answer = (UseDisposition, Option<PotionUtterance>);

/// One look at a use.
enum Turn {
    Answered(Answer),
    /// This use needs its owner and its transaction.
    NotFromMemory,
    /// The carried items moved. Plan again.
    Again,
    /// A commit-first action has the Character.
    Frozen,
}

const fn refused(disposition: UseDisposition) -> Turn {
    Turn::Answered((disposition, None))
}

/// What a planned use does when it is in the list.
enum Outcome {
    Use {
        kind: ItemUseKind,
        effect: Effect,
        vintage: bool,
        supply: Option<TypedDefinitionRef>,
    },
    Drink(TypedDefinitionRef, DrinkEffect),
    Pour,
}

struct Planned {
    id: [u8; 16],
    touches: Vec<[u8; 16]>,
    /// The item is worn, so its use moves the equipment as well.
    worn: bool,
    write: Arc<dyn QueuedItemWrite>,
    after: ItemUseInventory,
    outcome: Outcome,
}

/// The kinds that this module may answer.
enum Class<'a> {
    Food(Effect),
    Potion(&'a crate::content::ReferenceItemPotion),
    Fluid(u8),
}

/// An item in a carried bag, at any depth. A worn item is not found.
pub(in crate::gameplay_transport) fn entry_of(
    carried: &ItemUseInventory,
    id: [u8; 16],
) -> Option<&InventoryItem> {
    carried
        .backpack
        .iter()
        .flat_map(|backpack| &backpack.entries)
        .chain(carried.nested.iter().map(|(_, entry)| entry))
        .map(|entry| &entry.item)
        .find(|item| item.item_instance_id == id)
}

/// `None` leaves the item to its own owner. As `use_backpack_consumable_impl`, which goes
/// directly to the item writer for the same kinds.
fn class_of<'a>(
    record: &'a ItemProfileRecord,
    definition: &TypedDefinitionRef,
    fluid: Option<u8>,
) -> Option<Class<'a>> {
    let key = definition.production_key.as_str();
    if crate::durability::item_use::gourmet::is_gourmet_key(key)
        || Concoction::from_production_key(key).is_some()
        || promotion_scroll::points(&definition.family, key).is_some()
        || is_premium_scroll(&definition.family, key)
        || oteryn_gameplay_progression::condition_potions::PotionCondition::from_key(key).is_some()
    {
        return None;
    }
    match &record.semantics.consumption {
        ReferenceItemField::Known(ReferenceItemConsumption::Food(food))
            if food.regeneration_seconds > 0 =>
        {
            let effect = crystal_food(definition).unwrap_or(Effect::Food {
                seconds: food.regeneration_seconds,
                speech: None,
            });
            Some(Class::Food(effect))
        }
        ReferenceItemField::Known(ReferenceItemConsumption::Potion(potion)) => {
            Some(Class::Potion(potion))
        }
        _ => match (&record.semantics.fluid, fluid) {
            // The poison of a drink asks for the home town.
            (ReferenceItemField::Known(_), Some(6)) => None,
            (ReferenceItemField::Known(_), fluid) if crystal_food(definition).is_none() => {
                Some(Class::Fluid(fluid.unwrap_or(0)))
            }
            _ => None,
        },
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    /// The list of this Channel and the session of `fence` in it.
    pub(in crate::gameplay_transport) fn journal_of(
        &self,
        fence: &CurrentCharacterItemFence,
    ) -> Option<(&ChannelJournal, SaveSession)> {
        let journal = self.states.journal.get()?;
        (journal.is_on() && matches!(fence.runtime_scope, RuntimeScopeRefV1::Channel { .. }))
            .then(|| (&**journal, SaveSession::of(fence)))
    }

    pub(in crate::gameplay_transport) async fn carried_copy(
        &self,
        journal: &ChannelJournal,
        session: SaveSession,
        fence: CurrentCharacterItemFence,
    ) -> Option<Arc<ItemUseInventory>> {
        if let Some(known) = journal.carried(session) {
            return Some(known);
        }
        let read = journal.begin_carried_read(session)?;
        let stored = self
            .root
            .read_item_use_inventory(self.character, self.holder, fence)
            .await
            .ok()?;
        let stored = Arc::new(stored);
        journal
            .keep_carried(read, Arc::clone(&stored))
            .then_some(stored)
    }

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

    /// As [`Self::save_before_stored_items`] for an owner that writes nothing.
    pub(in crate::gameplay_transport) async fn save_before_a_stored_read(
        &self,
        fence: &CurrentCharacterItemFence,
    ) -> StoredItems {
        let Some((journal, session)) = self.journal_of(fence) else {
            return StoredItems::NothingRemembered;
        };
        if !journal
            .items_saved(&[session], &[], Instant::now() + SAVED_BEFORE_COMMAND)
            .await
        {
            return StoredItems::Behind;
        }
        journal.forget_carried(session.character);
        StoredItems::Saved
    }

    /// A worn item of `session` is used up in a fight. The next action reads what is carried.
    pub(in crate::gameplay_transport) fn worn_item_used_up(&self, session: GameSessionId) {
        if let Some(journal) = self.states.journal.get()
            && let Some(saved) = journal.session_of(session)
        {
            journal.forget_carried(saved.character);
        }
    }

    /// Give the unsaved actions of a session time to be saved, before a writer that takes
    /// [`ChannelSessionStates::server_item_write`]. The caller holds no lane, lock or slot.
    ///
    /// [`ChannelSessionStates::server_item_write`]: crate::gameplay_transport::ChannelSessionStates::server_item_write
    pub(in crate::gameplay_transport) async fn save_items_of(&self, session: GameSessionId) {
        if let Some(journal) = self.states.journal.get()
            && let Some(saved) = journal.session_of(session)
        {
            journal
                .items_saved(&[saved], &[], Instant::now() + SAVED_BEFORE_COMMAND)
                .await;
        }
    }

    /// One USE of a carried item, answered from memory. `None` leaves it to the owners that read
    /// and write the database; nothing has happened then.
    pub(in crate::gameplay_transport) async fn use_carried_from_memory(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        source: CarriedUse,
    ) -> Option<UseOutcome> {
        let session = command.game_session_id;
        let fence = command
            .item_fence
            .filter(|fence| fence.game_session_id == session)?;
        let (journal, saved) = self.journal_of(&fence)?;
        let deadline = Instant::now() + SAVED_WITHIN;
        let mut admitted = false;
        let mut answer = (UseDisposition::Rejected, None);
        for _ in 0..PLANS {
            // A repeated command is answered without the copy: its item may be used up.
            if let Some(known) = self.repeated_use(actor, command).await {
                answer = known;
                break;
            }
            if source == CarriedUse::Gone {
                return None;
            }
            let copy = self.carried_copy(journal, saved, fence).await;
            let turn = match copy {
                Some(copy) => {
                    self.use_turn(
                        actor,
                        command,
                        (fence, source),
                        (journal, &copy),
                        &mut admitted,
                    )
                    .await
                }
                None => Turn::NotFromMemory,
            };
            match turn {
                Turn::Answered(known) => {
                    answer = known;
                    break;
                }
                // The rate limit counted this attempt already, so it is not handed on.
                Turn::NotFromMemory if admitted => break,
                Turn::NotFromMemory => return None,
                Turn::Again => {}
                Turn::Frozen => {
                    let thawed = tokio::time::timeout_at(deadline, journal.thawed(&[saved])).await;
                    if thawed.is_err() {
                        break;
                    }
                }
            }
        }
        let (disposition, potion_utterance) = answer;
        if disposition == UseDisposition::Committed {
            self.complete_consumable(command, disposition);
        }
        Some(UseOutcome {
            disposition,
            committed: None,
            earned: EarnedNotice::NoneEarned,
            reward_granted: None,
            gate_message_id: None,
            potion_utterance,
            refusal_detail: None,
        })
    }

    pub(in crate::gameplay_transport) async fn repeated_use(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
    ) -> Option<(UseDisposition, Option<PotionUtterance>)> {
        let (runtime, mut states) = self.runtime_with_spell_states().await;
        let gate = states
            .item_uses
            .gate(&runtime, actor, command.game_session_id)?;
        gate.last
            .filter(|(id, _)| *id == command.command_id)
            .map(|(_, disposition)| (disposition, gate.last_utterance))
    }

    /// Check, plan, record and apply one use, without a wait between the first check and the
    /// effect: another action sees either nothing or all of it.
    async fn use_turn(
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

    /// Read the world bonuses of potions again when they are due. Called by the vitals cadence,
    /// so no potion waits for them.
    pub(in crate::gameplay_transport) async fn refresh_potion_bonuses(&self) {
        if !self
            .states
            .journal
            .get()
            .is_some_and(|journal| journal.is_on())
            || !self.states.potion_bonuses.claim(Instant::now())
        {
            return;
        }
        let read = Instant::now();
        let Ok(at) = unix_ms() else {
            return;
        };
        let (Ok(vintage), Ok(colours)) = (
            self.root
                .with_background_operation(self.root.vintage_potion_bonus(self.world_id))
                .await,
            self.root
                .with_background_operation(self.root.colours_potion_bonus(self.world_id, at))
                .await,
        ) else {
            return;
        };
        self.states.potion_bonuses.keep(Bonus {
            read,
            vintage,
            colours,
        });
    }

    /// The session of `game_session` in the list, for observers that hold no fence.
    fn remembered_session(
        &self,
        game_session: GameSessionId,
    ) -> Option<(&ChannelJournal, SaveSession)> {
        let journal = self.states.journal.get()?;
        journal
            .session_of(game_session)
            .map(|session| (&**journal, session))
    }

    /// The copy, or whether the stored rows may be read in its place.
    async fn remembered(&self, game_session: GameSessionId) -> Remembered<Arc<ItemUseInventory>> {
        let Some((journal, session)) = self.remembered_session(game_session) else {
            return Remembered::Stored;
        };
        if let Some(copy) = journal.carried(session) {
            return Remembered::Known(copy);
        }
        if journal
            .carried_saved(session, Instant::now() + SAVED_WITHIN)
            .await
        {
            Remembered::Stored
        } else {
            Remembered::Behind
        }
    }

    /// Domain 9 from memory. The copy has no equipment slots, so the worn items have those of the
    /// worn copy, and without one they keep the slots that `view` shows; when the two do not hold
    /// the same items the stored rows decide.
    pub(in crate::gameplay_transport) async fn inventory_from_memory(
        &self,
        game_session: GameSessionId,
        view: &SessionItemView,
    ) -> Remembered<InventoryItems> {
        let copy = match self.remembered(game_session).await {
            Remembered::Known(copy) => copy,
            Remembered::Stored => return Remembered::Stored,
            Remembered::Behind => return Remembered::Behind,
        };
        let index = {
            let runtime = self.runtime.lock().await;
            super::super::item_ref_admission::pinned_index(&runtime, self.active_generation)
        };
        // An equip in memory is newer than the view.
        let worn = self.states.owner_copies.worn(game_session);
        let shown = index.and_then(|index| shown_with_worn(&copy, index, view, worn.as_deref()));
        if let Some(shown) = shown {
            return Remembered::Known(shown);
        }
        let Some((journal, session)) = self.remembered_session(game_session) else {
            return Remembered::Stored;
        };
        if journal
            .carried_saved(session, Instant::now() + SAVED_WITHIN)
            .await
        {
            Remembered::Stored
        } else {
            Remembered::Behind
        }
    }

    /// Domain 9 for the first picture of a joined session, when memory holds all of it. Unsaved
    /// actions are in the copy, so nothing waits for their save. `None`: the stored rows decide.
    pub(in crate::gameplay_transport) fn joined_from_memory(
        &self,
        fence: &CurrentCharacterItemFence,
        index: &crate::content::item_ref::ItemDefinitionIndex,
        view: &SessionItemView,
    ) -> Option<InventoryItems> {
        let (journal, session) = self.journal_of(fence)?;
        let copy = journal.carried(session)?;
        let worn = self.states.owner_copies.worn(session.game_session);
        // The slots that a resumed view remembers may be older than the copy.
        if view.equip_drop() && worn.is_none() {
            return None;
        }
        shown_with_worn(&copy, index, view, worn.as_deref())
    }

    /// Before a stored fact about a carried item is only read: what the player did before is
    /// saved. The copy stays, because nothing is written. `false` when the save is late.
    pub(in crate::gameplay_transport) async fn saved_for_a_look(
        &self,
        game_session: GameSessionId,
    ) -> bool {
        let Some((journal, session)) = self.remembered_session(game_session) else {
            return true;
        };
        journal
            .items_saved(&[session], &[], Instant::now() + SAVED_BEFORE_COMMAND)
            .await
    }

    /// One carried item with what lies in it, from memory.
    pub(in crate::gameplay_transport) async fn remembered_container(
        &self,
        fence: &CurrentCharacterItemFence,
        container: [u8; 16],
    ) -> Remembered<crate::durability::item_loop_move::LoopContainer> {
        let Some((journal, session)) = self.journal_of(fence) else {
            return Remembered::Stored;
        };
        // The copy of the carried items names nothing in a worn quiver.
        let quiver = || {
            self.states
                .owner_copies
                .worn_quiver(session.game_session, container)
        };
        if let Some(found) = journal
            .carried(session)
            .and_then(|copy| container_of(&copy, container))
            .or_else(quiver)
        {
            return Remembered::Known(found);
        }
        if journal
            .carried_saved(session, Instant::now() + SAVED_WITHIN)
            .await
        {
            Remembered::Stored
        } else {
            Remembered::Behind
        }
    }
}

/// [`shown_inventory`] with the slots of the worn copy, or without one those that `view` shows.
fn shown_with_worn(
    copy: &ItemUseInventory,
    index: &crate::content::item_ref::ItemDefinitionIndex,
    view: &SessionItemView,
    worn: Option<&crate::durability::character_equipment::MovementEquipmentSnapshot>,
) -> Option<InventoryItems> {
    let slot = |item: [u8; 16]| match worn {
        Some(worn) => {
            let mut items = worn.equipment().items.iter();
            let worn = items.find(|worn| worn.item_instance_id == item)?;
            wire_slot(worn.slot)
        }
        None => view.equipped_slot(&ItemKey::Instance(item)),
    };
    let holds = worn.map(|worn| worn.equipment().items.len());
    shown_inventory(copy, index, view, (&slot, holds))
}

fn shown_inventory(
    copy: &ItemUseInventory,
    index: &crate::content::item_ref::ItemDefinitionIndex,
    view: &SessionItemView,
    // The slot of a worn item, and how many are worn. `None`: as many as `view` shows.
    (slot, holds): (&dyn Fn([u8; 16]) -> Option<EquipmentSlot>, Option<usize>),
) -> Option<InventoryItems> {
    let definition = |definition: &TypedDefinitionRef| {
        super::super::item_ref_admission::definition_ref(index, definition)
    };
    let backpack = copy.backpack.clone().map(|mut backpack| {
        backpack.fluids.clone_from(&copy.fluids);
        backpack
    });
    let mut shown = inventory_from_backpack(backpack.as_ref(), definition)?;
    if view.equip_drop() {
        for item in &copy.equipment {
            let key = ItemKey::Instance(item.item_instance_id);
            let slot = slot(item.item_instance_id)?;
            shown.equipment.push((
                slot,
                ViewItem {
                    appearance_id: appearance_of(&item.definition),
                    key,
                    item_definition_ref: definition(&item.definition)?,
                    count: NonZeroU32::new(item.quantity)?,
                    sub_type: copy
                        .fluids
                        .get(&item.item_instance_id)
                        .copied()
                        .map_or(0, u32::from),
                },
            ));
        }
        let worn = holds.unwrap_or_else(|| {
            EquipmentSlot::ALL
                .iter()
                .filter(|slot| view.equipped_item(**slot).is_some())
                .count()
        });
        if worn != shown.equipment.len() {
            return None;
        }
        shown.equipment.sort_by_key(|(slot, _)| *slot);
    }
    Some(shown)
}

fn container_of(
    copy: &ItemUseInventory,
    container: [u8; 16],
) -> Option<crate::durability::item_loop_move::LoopContainer> {
    let backpack = copy.backpack.as_ref()?;
    let (holder, parent, entries) = if backpack.backpack.item_instance_id == container {
        (&backpack.backpack, None, backpack.entries.clone())
    } else {
        let main = backpack.backpack.item_instance_id;
        let (parent, entry) = backpack
            .entries
            .iter()
            .map(|entry| (main, entry))
            .chain(copy.nested.iter().map(|(parent, entry)| (*parent, entry)))
            .find(|(_, entry)| entry.item.item_instance_id == container)?;
        // The copy keeps the entries of one container newest first.
        let entries = copy
            .nested
            .iter()
            .filter(|(parent, _)| *parent == container)
            .map(|(_, entry)| entry.clone())
            .collect();
        (&entry.item, Some(parent), entries)
    };
    let fluids = entries
        .iter()
        .filter_map(|entry: &BackpackEntry| {
            let id = entry.item.item_instance_id;
            copy.fluids.get(&id).map(|fluid| (id, *fluid))
        })
        .collect();
    Some(crate::durability::item_loop_move::LoopContainer {
        container: holder.clone(),
        parent,
        entries,
        capacity_override: None,
        fluids,
    })
}

fn plan_use(
    command: UseCommand,
    carried: &ItemUseInventory,
    (item, equipped): (&InventoryItem, bool),
    in_tibiadrome: bool,
    flask: ItemUseFlaskPlan,
    outcome: Outcome,
) -> Result<Planned, UseDisposition> {
    let Outcome::Use { kind, .. } = &outcome else {
        return Err(UseDisposition::Rejected);
    };
    let queued = plan_burn(
        command,
        carried,
        (item, equipped),
        in_tibiadrome,
        (*kind, flask),
    )?;
    Ok(Planned {
        id: queued.transaction_id(),
        touches: queued.touches(),
        worn: equipped,
        after: queued.after(carried).ok_or(UseDisposition::StaleState)?,
        write: Arc::new(queued),
        outcome,
    })
}

/// The transaction of one used unit, with every id and value fixed now.
fn plan_burn(
    command: UseCommand,
    carried: &ItemUseInventory,
    (item, equipped): (&InventoryItem, bool),
    in_tibiadrome: bool,
    (kind, flask): (ItemUseKind, ItemUseFlaskPlan),
) -> Result<QueuedUse, UseDisposition> {
    let rejected = |_| UseDisposition::Rejected;
    let id = crate::operator_files::uuid_v7().map_err(rejected)?;
    let request = ItemUseRequest {
        kind,
        command_id: command.command_id,
        content_revision: carried.content_revision.clone(),
        ruleset_revision: carried.ruleset_revision.clone(),
        sim_revision: entry_chest::SIM_REVISION.to_owned(),
        transaction_id: id,
        event_id: crate::operator_files::uuid_v7().map_err(rejected)?,
        occurred_at_unix_ms: unix_ms().map_err(|()| UseDisposition::Rejected)?,
        server_build_id: SERVER_BUILD_ID.to_owned(),
        source_item_instance_id: item.item_instance_id,
        source_definition: item.definition.clone(),
        source_quantity_before: item.quantity,
        flask,
    };
    QueuedUse::new(request, equipped, in_tibiadrome).ok_or(UseDisposition::Rejected)
}

/// One charge of a rune in a carried bag, with what is carried after it.
pub(in crate::gameplay_transport) fn rune_charge(
    command: UseCommand,
    fence: &CurrentCharacterItemFence,
    carried: &ItemUseInventory,
    item: &InventoryItem,
) -> Result<(QueuedItem, ItemUseInventory), UseDisposition> {
    let planned = plan_burn(
        command,
        carried,
        (item, false),
        false,
        (ItemUseKind::RuneCharge, ItemUseFlaskPlan::None),
    )?;
    let after = planned.after(carried).ok_or(UseDisposition::StaleState)?;
    let entry = QueuedItem::new(
        planned.transaction_id(),
        fence,
        planned.touches(),
        Arc::new(planned),
    );
    Ok((entry, after))
}

/// A drink, or a pour into `target`. As `drink` and `pour_fluid_between`.
fn plan_fluid(
    command: UseCommand,
    fence: CurrentCharacterItemFence,
    carried: &ItemUseInventory,
    (item, fluid): (&InventoryItem, u8),
    target: Option<&InventoryItem>,
) -> Result<Planned, UseDisposition> {
    let change = |item: &InventoryItem, before, after| ItemFluidChange {
        item_instance_id: item.item_instance_id,
        definition: item.definition.clone(),
        fluid_before: before,
        fluid_after: after,
    };
    let (own, other, outcome) = match target {
        None if fluid == 0 => return Err(UseDisposition::NothingToUse),
        None => (
            change(item, fluid, 0),
            None,
            Outcome::Drink(item.definition.clone(), drink_effect(fluid, false)),
        ),
        Some(target) if target.item_instance_id == item.item_instance_id => {
            return Err(UseDisposition::NothingToUse);
        }
        Some(target) => {
            let there = carried
                .fluids
                .get(&target.item_instance_id)
                .copied()
                .unwrap_or(0);
            // Only a whole move between a filled and an empty vessel.
            if fluid == 0 && there == 0 {
                return Err(UseDisposition::NothingToUse);
            }
            if fluid != 0 && there != 0 {
                return Err(UseDisposition::Rejected);
            }
            (
                change(item, fluid, there),
                Some(change(target, there, fluid)),
                Outcome::Pour,
            )
        }
    };
    let id = crate::operator_files::uuid_v7().map_err(|_| UseDisposition::Rejected)?;
    let request = ItemFluidRequest {
        command_id: command.command_id,
        transaction_id: id,
        change: own,
        other,
    };
    let queued = QueuedFluid::new(fence, request, original_consumable_wire(command))
        .ok_or(UseDisposition::Rejected)?;
    Ok(Planned {
        id,
        touches: queued.touches(),
        worn: false,
        after: queued.after(carried).ok_or(UseDisposition::StaleState)?,
        write: Arc::new(queued),
        outcome,
    })
}
