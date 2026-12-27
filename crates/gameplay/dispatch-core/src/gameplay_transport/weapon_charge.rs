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
/// The pause before the end of a session looks at its weapon again.
pub const LOOK_AGAIN: Duration = Duration::from_millis(50);

/// How often a command without a list writes the count again because a swing came after the write.
pub const WRITES_BEFORE_COMMAND: usize = 3;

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
    /// Outside the list: the write that was begun and how much of `spent` it takes. Its outcome
    /// may be unknown, so a repeat has the same id, in the list too.
    writing: Option<([u8; 16], u32)>,
    /// Since when something is owed, or the last try to write it without a list.
    pub owed: Option<Instant>,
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
    pub fn kept(&self) -> u32 {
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

    /// Empty, and the clock has not ended it yet. Never a weapon that turns into nothing.
    pub fn is_empty(&self) -> bool {
        self.left == Some(0)
    }

    /// Take what the row holds, when nothing was recorded since `marks`. True: the weapon is
    /// empty and its count is saved. Uses that came before the read may be more than the weapon
    /// had, and what it did not have is not owed.
    pub fn learn(&mut self, marks: u64, stored: u32) -> bool {
        if self.marks != marks || self.writing.is_some() {
            return false;
        }
        // The entry left the last charge of an empty weapon in the row.
        let empty = self.left == Some(0) && stored <= 1 && self.spent == 0;
        if !empty {
            self.spent = self.spent.min(stored.saturating_sub(self.kept()));
            if self.spent == 0 {
                self.owed = None;
            }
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
            self.paid(charges);
        }
    }

    /// What goes into the list next. A write outside it that may be in the store goes first and
    /// keeps its id, so it pays once.
    pub fn next_entry(&self) -> Option<([u8; 16], u32)> {
        match self.writing {
            Some(begun) => Some(begun),
            None => Some((super::channel_journal::new_id()?, self.spent)),
        }
    }

    /// The list took `charges` of what is owed.
    pub fn entered(&mut self, charges: u32) {
        self.writing = None;
        self.paid(charges);
    }

    pub fn paid(&mut self, charges: u32) {
        self.spent = self.spent.saturating_sub(charges);
        self.marks = self.marks.saturating_add(1);
        self.owed = (self.spent > 0).then(Instant::now);
    }
}

/// What the clock has to do for the weapons of a session.
pub enum Due {
    Nothing,
    Read { item: [u8; 16], marks: u64 },
    End(Box<TimedRequest>),
}

/// What a look at the rows of used weapons brought.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum UsedWeapons {
    Read,
    /// The store is busy or behind the list: try again.
    Later,
    /// The store has no such row for this session, and another try changes nothing.
    Refused,
}

pub type Lanes = HashMap<[u8; 16], Lane>;

/// Leaf locks, never held across an await. Under `lanes` only `commands` and the list of the
/// Channel are locked.
#[derive(Default)]
pub struct WeaponCharges {
    lanes: Mutex<HashMap<GameSessionId, Lanes>>,
    /// Sessions whose command may move their weapon, where no list knows of the command.
    commands: Mutex<HashSet<GameSessionId>>,
    /// How many of the next looks at the rows of used weapons fail.
    #[cfg(any(test, feature = "test-support"))]
    pub failing_reads: std::sync::atomic::AtomicU32,
}

impl WeaponCharges {
    pub fn lock(&self) -> MutexGuard<'_, HashMap<GameSessionId, Lanes>> {
        self.lanes.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn commands(&self) -> MutexGuard<'_, HashSet<GameSessionId>> {
        self.commands.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Let a command begin that may move the weapon, when nothing is owed. Its swings wait until
    /// [`Self::end_command`]. False: a swing came after the last write, and no command began.
    pub fn begin_command_if_paid(&self, session: GameSessionId) -> bool {
        let sessions = self.lock();
        let paid = sessions
            .get(&session)
            .is_none_or(|lanes| lanes.values().all(|lane| lane.spent == 0));
        if paid {
            self.commands().insert(session);
        }
        paid
    }

    pub fn end_command(&self, session: GameSessionId) {
        self.commands().remove(&session);
    }

    pub fn in_command(&self, session: GameSessionId) -> bool {
        self.commands().contains(&session)
    }

    pub fn retain(&self, present: &HashSet<GameSessionId>) {
        self.lock().retain(|session, _| present.contains(session));
        self.commands().retain(|session| present.contains(session));
    }

    /// The player goes on in another session, maybe of another scope.
    pub fn follow(&self, old: GameSessionId, destination: &Self, new: GameSessionId) {
        self.end_command(old);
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

    /// Whether a weapon of anybody lost charges that no list took yet.
    pub fn any_spent(&self) -> bool {
        let sessions = self.lock();
        let mut lanes = sessions.values().flatten();
        lanes.any(|(_, lane)| lane.spent > 0)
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
        for (item, lane) in lanes {
            while lane.spent > 0 {
                let Some((transaction, charges)) = lane.next_entry() else {
                    all = false;
                    break;
                };
                let spent = SpentCharges {
                    transaction,
                    item: *item,
                    definition: lane.weapon.definition.clone(),
                    charges,
                };
                if journal.record_beside(spent.into_queued(fence)).is_err() {
                    all = false;
                    break;
                }
                lane.entered(charges);
            }
        }
        all
    }

    /// Weapons that were used before their row was read, each with its `marks`.
    pub fn unread(&self, session: GameSessionId) -> Vec<([u8; 16], u64)> {
        let sessions = self.lock();
        let lanes = sessions.get(&session).into_iter().flatten();
        lanes
            .filter(|(_, lane)| lane.left.is_none() && lane.spent > 0 && lane.writing.is_none())
            .map(|(item, lane)| (*item, lane.marks))
            .collect()
    }

    /// Whether a weapon that turns into another one was used before its row was read, so nobody
    /// knows whether it is empty.
    pub fn may_be_empty(&self, session: GameSessionId) -> bool {
        self.lock().get(&session).is_some_and(|lanes| {
            lanes
                .values()
                .any(|lane| lane.kept() == 0 && lane.left.is_none() && lane.spent > 0)
        })
    }

    /// Whether the clock still has to end a weapon of this session.
    pub fn has_empty(&self, session: GameSessionId) -> bool {
        self.lock()
            .get(&session)
            .is_some_and(|lanes| lanes.values().any(Lane::is_empty))
    }

    /// Every session that owes something.
    pub fn debtors(&self) -> Vec<GameSessionId> {
        let sessions = self.lock();
        let owing = sessions
            .iter()
            .filter(|(_, lanes)| lanes.values().any(|lane| lane.spent > 0));
        owing.map(|(session, _)| *session).collect()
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

    /// The worn weapon is `item`. What is not worn any more only waits for its last entry, or for
    /// its end when it is empty.
    pub fn due(&self, session: GameSessionId, item: Option<([u8; 16], ChargedWeapon)>) -> Due {
        let mut sessions = self.lock();
        let worn = item.as_ref().map(|(item, _)| *item);
        if let Some(lanes) = sessions.get_mut(&session) {
            lanes.retain(|item, lane| {
                Some(*item) == worn || lane.spent > 0 || lane.is_empty() || lane.ending.is_some()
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
        worn.and_then(|item| lanes.get_key_value(&item))
            .filter(|(_, lane)| lane.asks())
            .or_else(|| {
                lanes
                    .iter()
                    .find(|(_, lane)| lane.is_empty() && lane.asks())
            })
            .map_or(Due::Nothing, |(item, lane)| Due::Read {
                item: *item,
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

    /// Whether the row of this weapon was read.
    #[cfg(any(test, feature = "test-support"))]
    pub fn is_known(&self, session: GameSessionId, item: [u8; 16]) -> bool {
        self.with(session, item, |lane| lane.left.is_some())
            .unwrap_or(false)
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

    /// The weapon as a content without a target for it has it.
    #[cfg(any(test, feature = "test-support"))]
    pub fn turns_into_nothing(&self, session: GameSessionId, item: [u8; 16]) {
        self.with(session, item, |lane| lane.weapon.turns_into = None);
    }
}
