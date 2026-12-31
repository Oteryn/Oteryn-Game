//! Core part of `gameplay_transport::item_use::from_memory`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;
use crate::durability::channel_batch::SaveSession;
use crate::durability::item_transfer::InventoryItem;
use crate::durability::item_use::ItemUseInventory;
use crate::gameplay_transport::channel_journal::ChannelJournal;
pub use crate::gameplay_transport::item_use::SAVED_BEFORE_COMMAND;
use crate::gameplay_transport::item_view::InventoryItems;
use crate::gameplay_transport::item_view::SessionItemView;
use crate::gameplay_transport::item_view::ViewItem;
use crate::gameplay_transport::item_view::appearance_of;
use crate::gameplay_transport::item_view::inventory_from_backpack;
use oteryn_protocol_oteryn::item_view::EquipmentSlot;
use oteryn_protocol_oteryn::item_view::wire_slot;
use oteryn_protocol_oteryn::world_object::PotionUtterance;
use std::sync::Mutex;
use std::sync::PoisonError;
use std::time::Duration;
use tokio::time::Instant;

/// How many moves of one actor memory answers in a second. A stored move takes a commit, so
/// nobody ever made more; without a bound one player could fill the list of the Channel.
const MOVES_PER_SECOND: usize = 10;

/// What memory knows of a Quick Loot command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QuickLooted {
    New,
    /// It went to its transaction. Only the receipt tells whether that committed.
    Stored,
    /// The result that the player got.
    Answered(Vec<u8>),
}

impl ItemUseGates {
    pub fn last_move(&self, actor: ExactActorRef, session: GameSessionId) -> Option<u64> {
        self.0
            .iter()
            .find(|(present, held, _)| *present == actor && *held == session)
            .and_then(|(_, _, gate)| gate.last_move)
    }

    /// The command of a rune that memory cast, so that its repeat gets the same answer.
    pub fn rune_used(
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
    pub fn admit_move(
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
    pub fn quick_looted(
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
    pub fn keep_quick_loot(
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

    pub fn moved(&mut self, actor: ExactActorRef, session: GameSessionId, command: u64) {
        if let Some((_, _, gate)) = self
            .0
            .iter_mut()
            .find(|(present, held, _)| *present == actor && *held == session)
        {
            gate.last_move = Some(command);
        }
    }
}

/// How often one use is planned again because the carried items moved under it.
pub const PLANS: usize = 4;

/// How long an action waits for the save of the actions before it. As one attempt of a save.
pub const SAVED_WITHIN: Duration = Duration::from_secs(5);

/// An item in a carried bag, at any depth. A worn item is not found.
pub fn entry_of(carried: &ItemUseInventory, id: [u8; 16]) -> Option<&InventoryItem> {
    carried
        .backpack
        .iter()
        .flat_map(|backpack| &backpack.entries)
        .chain(carried.nested.iter().map(|(_, entry)| entry))
        .map(|entry| &entry.item)
        .find(|item| item.item_instance_id == id)
}

/// How long the world bonuses of potions stand, and when they are too old to be used.
const BONUS_FRESH: Duration = Duration::from_secs(30);

const BONUS_LIMIT: Duration = Duration::from_secs(120);

#[derive(Debug, Clone, Copy)]
pub struct Bonus {
    pub read: Instant,
    pub vintage_until_ms: Option<i64>,
    pub colours_until_ms: Option<i64>,
}

impl Bonus {
    pub fn active_at(self, now_ms: i64) -> (bool, bool) {
        (
            self.vintage_until_ms.is_some_and(|until| now_ms < until),
            self.colours_until_ms.is_some_and(|until| now_ms < until),
        )
    }
}

#[cfg(test)]
mod potion_bonus_tests {
    use super::*;

    #[test]
    fn cached_potion_bonuses_expire_at_each_reward_deadline() {
        let cache = PotionBonuses::default();
        let read = Instant::now();
        cache.keep(Bonus {
            read,
            vintage_until_ms: Some(1_000),
            colours_until_ms: Some(2_000),
        });
        let active = |now_ms| {
            cache
                .known(read + Duration::from_millis(1))
                .map(|bonus| bonus.active_at(now_ms))
        };
        assert_eq!(active(999), Some((true, true)));
        assert_eq!(active(1_000), Some((false, true)));
        assert_eq!(active(2_000), Some((false, false)));
    }
}

/// The world bonuses of potions on this Channel. A leaf lock.
#[derive(Debug, Default)]
pub struct PotionBonuses(Mutex<(Option<Instant>, Option<Bonus>)>);

impl PotionBonuses {
    pub fn known(&self, now: Instant) -> Option<Bonus> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .1
            .filter(|bonus| now.saturating_duration_since(bonus.read) < BONUS_LIMIT)
    }

    /// True for the one caller that reads them now.
    pub fn claim(&self, now: Instant) -> bool {
        let mut state = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let due = state
            .0
            .is_none_or(|asked| now.saturating_duration_since(asked) >= BONUS_FRESH);
        if due {
            state.0 = Some(now);
        }
        due
    }

    pub fn keep(&self, bonus: Bonus) {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).1 = Some(bonus);
    }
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

impl AdmissionOwners<'_, '_, '_> {
    /// The list of this Channel and the session of `fence` in it.
    pub fn journal_of(
        &self,
        fence: &CurrentCharacterItemFence,
    ) -> Option<(&ChannelJournal, SaveSession)> {
        let journal = self.states.journal.get()?;
        (journal.is_on() && matches!(fence.runtime_scope, RuntimeScopeRefV1::Channel { .. }))
            .then(|| (&**journal, SaveSession::of(fence)))
    }

    pub async fn carried_copy(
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

    /// A worn item of `session` is used up in a fight. The next action reads what is carried.
    pub fn worn_item_used_up(&self, session: GameSessionId) {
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
    pub async fn save_items_of(&self, session: GameSessionId) {
        if let Some(journal) = self.states.journal.get()
            && let Some(saved) = journal.session_of(session)
        {
            journal
                .items_saved(&[saved], &[], Instant::now() + SAVED_BEFORE_COMMAND)
                .await;
        }
    }

    pub async fn repeated_use(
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

    /// The session of `game_session` in the list, for observers that hold no fence.
    pub fn remembered_session(
        &self,
        game_session: GameSessionId,
    ) -> Option<(&ChannelJournal, SaveSession)> {
        let journal = self.states.journal.get()?;
        journal
            .session_of(game_session)
            .map(|session| (&**journal, session))
    }

    /// Before a stored fact about a carried item is only read: what the player did before is
    /// saved. The copy stays, because nothing is written. `false` when the save is late.
    pub async fn saved_for_a_look(&self, game_session: GameSessionId) -> bool {
        let Some((journal, session)) = self.remembered_session(game_session) else {
            return true;
        };
        journal
            .items_saved(&[session], &[], Instant::now() + SAVED_BEFORE_COMMAND)
            .await
    }

    /// One carried item with what lies in it, from memory.
    pub async fn remembered_container(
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

impl AdmissionOwners<'_, '_, '_> {
    /// As `Self::save_before_stored_items` for an owner that writes nothing.
    pub async fn save_before_a_stored_read(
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

    /// The copy, or whether the stored rows may be read in its place.
    pub async fn remembered(
        &self,
        game_session: GameSessionId,
    ) -> Remembered<Arc<ItemUseInventory>> {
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
}

impl AdmissionOwners<'_, '_, '_> {
    /// Domain 9 from memory. The copy has no equipment slots, so the worn items have those of the
    /// worn copy, and without one they keep the slots that `view` shows; when the two do not hold
    /// the same items the stored rows decide.
    pub async fn inventory_from_memory(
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
        let native = self
            .active_generation
            .and_then(|content| content.native_gameplay());
        let shown =
            index.and_then(|index| shown_with_worn(&copy, (index, native), view, worn.as_deref()));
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
    pub fn joined_from_memory(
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
        let native = self
            .active_generation
            .and_then(|content| content.native_gameplay());
        shown_with_worn(&copy, (index, native), view, worn.as_deref())
    }
}

/// [`shown_inventory`] with the slots of the worn copy, or without one those that `view` shows.
fn shown_with_worn(
    copy: &ItemUseInventory,
    content: ShownContent<'_>,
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
    shown_inventory(copy, content, view, (&slot, holds))
}

/// The numbers of the shown items, and the content that gives a worn item its active form.
type ShownContent<'a> = (
    &'a crate::content::item_ref::ItemDefinitionIndex,
    Option<&'a crate::content::native_gameplay::NativeGameplayState>,
);

fn shown_inventory(
    copy: &ItemUseInventory,
    (index, native): ShownContent<'_>,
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
            // As the stored slots show it: a ring that runs out is worn in its active form.
            let worn = match native {
                Some(native) => crate::gameplay_transport::timed_item_content::equipped_definition(
                    native,
                    &item.definition,
                )?,
                None => item.definition.clone(),
            };
            shown.equipment.push((
                slot,
                ViewItem {
                    appearance_id: appearance_of(&worn),
                    key,
                    item_definition_ref: definition(&worn)?,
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

impl AdmissionOwners<'_, '_, '_> {
    /// The command that `Self::save_before_stored_items` let begin is over.
    pub fn end_stored_command(&self, session: GameSessionId) {
        if let Some(journal) = self.states.journal.get() {
            // A command that was answered from memory changed nothing that a kill reads.
            if journal.end_command(session) {
                self.states.kill_copies.forget(session);
            }
        }
        self.states.timed_items.weapon_charges.end_command(session);
    }
}
