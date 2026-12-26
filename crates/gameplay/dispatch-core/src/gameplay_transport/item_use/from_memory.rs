//! Core part of `gameplay_transport::item_use::from_memory`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;
use crate::durability::item_transfer::InventoryItem;
use crate::durability::item_use::ItemUseInventory;
pub use crate::gameplay_transport::item_use::SAVED_BEFORE_COMMAND;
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
    pub vintage: bool,
    pub colours: bool,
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
