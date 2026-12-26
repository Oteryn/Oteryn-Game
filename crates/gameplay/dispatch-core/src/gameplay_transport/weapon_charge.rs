//! The charges of a wielded weapon, as an enchanted sword has them. Crystal takes one for each
//! creature that a swing is used on (`weapons.cpp:446-451`) and one for each cast of a spell that
//! says so (`weapons.cpp:543-548`), and turns the weapon into what it decays to when none is left
//! (`Game::transformItem`, `game.cpp:3084-3111`).
//!
//! A hit only counts here, in memory. Each round of the saver puts the count of a weapon into the
//! list of the Channel as one entry, so a crash gives back one round and no more. The entry never
//! takes the last charge of the row: the clock of the worn items ends the weapon when its count is
//! saved. A weapon whose content names nothing that it turns into keeps its last charge.
//!
//! A Channel without a list (`background_save = false`) writes the count by itself, at most once in
//! [`UNLISTED_EVERY`] and before whatever the list would have been saved for: the end of the
//! session, a command on stored items and a death.

use super::channel_journal::ChannelJournal;
use super::timed_item_content::facts;
use crate::content::native_gameplay::NativeGameplayState;
use crate::durability::character_equipment::EquippedItem;
use crate::durability::item_timed_runtime::SpentCharges;
use crate::durability::item_timed_runtime::TimedRequest;
use crate::durability::item_timed_state::TimedDefinitionFacts;
use crate::durability::item_timed_state::TimedExpiryTarget;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::foundation::GameSessionId;
use sha2::Digest;
use std::collections::HashMap;
use std::collections::HashSet;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;
use std::time::Duration;
use std::time::Instant;

/// The spells of Crystal with `COMBAT_PARAM_USECHARGES` (`data/scripts/spells/attack/`). The one
/// of Inflict Wound is misspelled there and does nothing.
pub const SPELLS_THAT_USE_A_CHARGE: [&str; 8] = [
    "candidate:spell/annihilation",
    "candidate:spell/berserk",
    "candidate:spell/brutal_strike",
    "candidate:spell/fierce_berserk",
    "candidate:spell/front_sweep",
    "candidate:spell/groundshaker",
    "candidate:spell/lesser_front_sweep",
    "candidate:spell/whirlwind_throw",
];

pub fn spell_uses_a_charge(key: &str) -> bool {
    SPELLS_THAT_USE_A_CHARGE.contains(&key)
}

/// The least time between two writes of a player's count without a list, as the list is saved.
const UNLISTED_EVERY: Duration = Duration::from_secs(5);

#[derive(Debug, Clone)]
pub struct ChargedWeapon {
    pub definition: TimedDefinitionFacts,
    /// What it is when it is empty. Absent while the content does not say it.
    pub turns_into: Option<TimedExpiryTarget>,
}

impl ChargedWeapon {
    /// `None` for a weapon that also runs out by time, which belongs to the clock.
    pub fn of(content: &NativeGameplayState, item: &EquippedItem) -> Option<Self> {
        let (definition, turns_into) = facts(content, &item.definition)?;
        (definition.full.charges().is_some() && definition.full.remaining_ms().is_none()).then_some(
            Self {
                definition,
                turns_into,
            },
        )
    }
}

#[derive(Debug)]
pub struct Lane {
    pub weapon: ChargedWeapon,
    /// Spent, and not in the list yet.
    pub spent: u32,
    /// How often the count was put into the list.
    pub marks: u64,
    /// What the weapon has now. Absent until the row was read.
    pub left: Option<u32>,
    /// The end that was asked for. Its outcome may be unknown.
    pub ending: Option<TimedRequest>,
    /// Without a list: the write that was begun and how much of `spent` it takes. Its outcome may
    /// be unknown, so a repeat has the same id.
    writing: Option<([u8; 16], u32)>,
    /// Since when something is owed, or the last try to write it without a list.
    owed: Option<Instant>,
}

impl Lane {
    pub fn new(weapon: ChargedWeapon) -> Self {
        Self {
            weapon,
            spent: 0,
            marks: 0,
            left: None,
            ending: None,
            writing: None,
            owed: None,
        }
    }

    /// What a weapon that turns into nothing never loses.
    fn kept(&self) -> u32 {
        u32::from(self.weapon.turns_into.is_none())
    }

    pub fn spend(&mut self) {
        if self.ending.is_some() || self.left.is_some_and(|left| left <= self.kept()) {
            return;
        }
        self.spent = self.spent.saturating_add(1);
        self.owed.get_or_insert_with(Instant::now);
        if let Some(left) = &mut self.left {
            *left -= 1;
        }
    }

    /// Whether the row has something to say: it is not known, or the weapon may be empty.
    pub fn asks(&self) -> bool {
        self.left.is_none() || (self.spent == 0 && self.left == Some(0))
    }

    /// Take what the row holds, when nothing was recorded since `marks`. True: the weapon is
    /// empty and its count is saved.
    pub fn learn(&mut self, marks: u64, stored: u32) -> bool {
        if self.marks != marks || self.writing.is_some() {
            return false;
        }
        // The entry left the last charge of an empty weapon in the row.
        let empty = self.left == Some(0) && stored <= 1 && self.spent == 0;
        if !empty {
            self.left = Some(stored.saturating_sub(self.spent).max(self.kept()));
        }
        empty
    }

    /// Without a list: what to write now, `None` while nothing is owed or it is too soon.
    pub fn begin_write(&mut self, force: bool) -> Option<([u8; 16], u32)> {
        if self.spent == 0 || !(force || self.owed.is_none_or(|at| at.elapsed() >= UNLISTED_EVERY))
        {
            return None;
        }
        if self.writing.is_none() {
            self.writing = Some((super::channel_journal::new_id()?, self.spent));
        }
        self.owed = Some(Instant::now());
        self.writing
    }

    /// The write `transaction` is over. Uses since it began are still owed.
    pub fn end_write(&mut self, transaction: [u8; 16]) {
        if let Some((_, charges)) = self.writing.take_if(|(id, _)| *id == transaction) {
            self.spent = self.spent.saturating_sub(charges);
            self.marks = self.marks.saturating_add(1);
            self.owed = (self.spent > 0).then(Instant::now);
        }
    }
}

/// What the clock has to do for the worn weapon of a session.
pub enum Due {
    Nothing,
    Read { item: [u8; 16], marks: u64 },
    End(Box<TimedRequest>),
}

pub type Lanes = HashMap<[u8; 16], Lane>;

/// A leaf lock, never held across an await. Only the list of the Channel is locked under it.
#[derive(Default)]
pub struct WeaponCharges(Mutex<HashMap<GameSessionId, Lanes>>);

impl WeaponCharges {
    fn lock(&self) -> MutexGuard<'_, HashMap<GameSessionId, Lanes>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn retain(&self, present: &HashSet<GameSessionId>) {
        self.lock().retain(|session, _| present.contains(session));
    }

    /// The player goes on in another session, maybe of another scope.
    pub fn follow(&self, old: GameSessionId, destination: &Self, new: GameSessionId) {
        let lanes = self.lock().remove(&old);
        if let Some(lanes) = lanes {
            destination.lock().insert(new, lanes);
        }
    }

    pub fn spend(
        &self,
        session: GameSessionId,
        item: [u8; 16],
        weapon: impl FnOnce() -> Option<ChargedWeapon>,
    ) {
        use std::collections::hash_map::Entry;
        let mut sessions = self.lock();
        match sessions.entry(session).or_default().entry(item) {
            Entry::Occupied(lane) => lane.into_mut().spend(),
            Entry::Vacant(lane) => {
                if let Some(weapon) = weapon() {
                    lane.insert(Lane::new(weapon)).spend();
                }
            }
        }
    }

    /// Put what the weapons of a session lost into the list, one entry for each. What the list
    /// does not take now goes with the next round.
    pub fn record(&self, fence: &CurrentCharacterItemFence, journal: &ChannelJournal) {
        if let Some(lanes) = self.lock().get_mut(&fence.game_session_id) {
            Self::record_lanes(lanes, fence, journal);
        }
    }

    /// Put what the weapons of a session lost into the list, and only then let its command begin,
    /// because the list takes no such entry during a command. No swing comes between the two, and
    /// the swings of the weapon wait for the end of the command.
    /// False: the list did not take everything, and no command began.
    pub fn record_before_command(
        &self,
        fence: &CurrentCharacterItemFence,
        journal: &ChannelJournal,
    ) -> bool {
        let mut sessions = self.lock();
        let recorded = sessions
            .get_mut(&fence.game_session_id)
            .is_none_or(|lanes| Self::record_lanes(lanes, fence, journal));
        if recorded {
            journal.begin_command(fence.game_session_id);
        }
        recorded
    }

    /// Whether the list took every entry.
    fn record_lanes(
        lanes: &mut Lanes,
        fence: &CurrentCharacterItemFence,
        journal: &ChannelJournal,
    ) -> bool {
        let mut all = true;
        for (item, lane) in lanes.iter_mut().filter(|(_, lane)| lane.spent > 0) {
            let Some(transaction) = super::channel_journal::new_id() else {
                all = false;
                continue;
            };
            let spent = SpentCharges {
                transaction,
                item: *item,
                definition: lane.weapon.definition.clone(),
                charges: lane.spent,
            };
            if journal.record_beside(spent.into_queued(fence)).is_ok() {
                lane.spent = 0;
                lane.marks = lane.marks.saturating_add(1);
            } else {
                all = false;
            }
        }
        all
    }

    pub fn owes(&self, session: GameSessionId) -> bool {
        self.lock()
            .get(&session)
            .is_some_and(|lanes| lanes.values().any(|lane| lane.spent > 0))
    }

    pub fn begin_writes(&self, session: GameSessionId, force: bool) -> Vec<SpentCharges> {
        let mut sessions = self.lock();
        let lanes = sessions.get_mut(&session).into_iter().flatten();
        lanes
            .filter_map(|(item, lane)| {
                let (transaction, charges) = lane.begin_write(force)?;
                Some(SpentCharges {
                    transaction,
                    item: *item,
                    definition: lane.weapon.definition.clone(),
                    charges,
                })
            })
            .collect()
    }

    /// The worn weapon is `item`. What is not worn any more only waits for its last entry.
    pub fn due(&self, session: GameSessionId, item: Option<([u8; 16], ChargedWeapon)>) -> Due {
        let mut sessions = self.lock();
        let worn = item.as_ref().map(|(item, _)| *item);
        if let Some(lanes) = sessions.get_mut(&session) {
            lanes.retain(|item, lane| {
                Some(*item) == worn || lane.spent > 0 || lane.ending.is_some()
            });
        }
        if let Some((item, weapon)) = item {
            sessions
                .entry(session)
                .or_default()
                .entry(item)
                .or_insert_with(|| Lane::new(weapon));
        }
        let Some(lanes) = sessions.get(&session) else {
            return Due::Nothing;
        };
        // An end whose outcome is unknown comes first. It may have changed the worn weapon.
        if let Some(request) = lanes.values().find_map(|lane| lane.ending.clone()) {
            return Due::End(Box::new(request));
        }
        worn.and_then(|item| Some((item, lanes.get(&item)?)))
            .filter(|(_, lane)| lane.asks())
            .map_or(Due::Nothing, |(item, lane)| Due::Read {
                item,
                marks: lane.marks,
            })
    }

    pub fn with<T>(
        &self,
        session: GameSessionId,
        item: [u8; 16],
        change: impl FnOnce(&mut Lane) -> T,
    ) -> Option<T> {
        self.lock().get_mut(&session)?.get_mut(&item).map(change)
    }

    pub fn forget(&self, session: GameSessionId, item: [u8; 16]) {
        if let Some(lanes) = self.lock().get_mut(&session) {
            lanes.remove(&item);
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn unsaved(&self, session: GameSessionId, item: [u8; 16]) -> u32 {
        self.with(session, item, |lane| lane.spent).unwrap_or(0)
    }

    /// One more use of this weapon.
    #[cfg(any(test, feature = "test-support"))]
    pub fn swing_again(&self, session: GameSessionId, item: [u8; 16]) {
        self.with(session, item, Lane::spend);
    }

    /// What the content would say with a target for this weapon.
    #[cfg(any(test, feature = "test-support"))]
    pub fn turns_into(&self, session: GameSessionId, item: [u8; 16], target: TimedExpiryTarget) {
        self.with(session, item, |lane| lane.weapon.turns_into = Some(target));
    }
}
