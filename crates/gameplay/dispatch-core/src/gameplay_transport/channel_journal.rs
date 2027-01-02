//! Core part of `gameplay_transport::channel_journal`, moved unchanged from `oteryn-gameplay-dispatch`.

pub mod figures;
pub mod held;
pub mod list;
pub mod saver;

use super::SecureIdentifiers;
use crate::domain::CharacterId;
use crate::durability::channel_batch::ConditionValue;
use crate::durability::channel_batch::ExperiencePoint;
use crate::durability::channel_batch::ExperienceRules;
use crate::durability::channel_batch::KillFacts;
use crate::durability::channel_batch::MAX_GROUP_ITEMS;
use crate::durability::channel_batch::PositionValue;
use crate::durability::channel_batch::SaveSession;
use crate::durability::channel_batch::SavedTraining;
use crate::durability::channel_batch::TrainingChange;
use crate::durability::character_progression::ExperienceRewardOccurrence;
use crate::durability::experience_gate::ExperienceGate;
use crate::durability::experience_gate::Hold;
use crate::durability::item_loop_move::LoopGroundItem;
use crate::durability::item_mint::queued::CorpseStage;
use crate::durability::item_queue::NewCorpse;
use crate::durability::item_queue::QueuedItem;
use crate::durability::item_transfer::queued::CorpseCopy;
use crate::durability::item_use::ItemUseInventory;
use crate::foundation::GameSessionId;
use crate::foundation::RuntimeScopeRefV1;
use crate::foundation::ScopeOwnershipGeneration;
pub use figures::Figures;
pub use list::AgedCorpses;
use list::Freeze;
use list::List;
pub use saver::ChannelOwner;
use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;
use std::time::Duration;
use tokio::sync::Notify;
use tokio::time::Instant;

/// The clock of the list (design 3.1 and 3.2), and the size of its saves.
#[derive(Debug, Clone, Copy)]
pub struct Timing {
    /// From one save to the next.
    pub save: Duration,
    /// Unsaved play of this age stops new item actions and new sessions.
    pub brake: Duration,
    /// Unsaved play of this age stops the Channel. Nothing older can be lost.
    pub hold: Duration,
    /// A hold of this length disconnects the players.
    pub disconnect: Duration,
    /// From the save that ends a hold until play goes on.
    pub countdown: Duration,
    /// Three dropped entries in this time close the Channel for new sessions.
    pub drop_window: Duration,
    /// How long one attempt to save may take.
    pub attempt: Duration,
    /// Between two attempts of one save.
    pub retry: Duration,
    /// How long a planned stop may save.
    pub stop: Duration,
    /// The most item actions of one save.
    pub group_items: usize,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            save: Duration::from_secs(5),
            brake: Duration::from_secs(7),
            hold: Duration::from_secs(10),
            disconnect: Duration::from_secs(60),
            countdown: Duration::from_secs(3),
            drop_window: Duration::from_secs(600),
            attempt: Duration::from_secs(5),
            retry: Duration::from_millis(100),
            stop: Duration::from_secs(60),
            group_items: MAX_GROUP_ITEMS,
        }
    }
}

/// How play may go on now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Play {
    Normal,
    /// Moving and fighting go on. Item actions and new sessions wait.
    Brake,
    /// The Channel stands still: no damage, steps, monsters or timers.
    Held,
    /// As `Held`, and the players are disconnected with a message.
    HeldTooLong,
}

/// Why a change is not in the list. The caller keeps it and does what the variant says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotRecorded {
    /// The background save is off: write at once, as before.
    Off,
    /// A commit-first action has the Character: wait for [`ChannelJournal::thawed`], then again.
    Frozen,
    /// Unsaved play is too old for a new item action. Refuse it; moving and fighting go on.
    Brake,
    /// The Channel is held: nothing may happen now.
    Held,
    /// The list is full. As `Held`.
    Full,
    /// The values do not continue the unsaved ones: a commit-first action with fresh values. For
    /// an item action: the carried items moved since it was planned, so plan it again.
    Differs,
    /// The play of this session is over. It is about to be disconnected.
    Ended,
    /// The Channel stops or another owner has it.
    Closed,
}

/// Why a commit-first action may not start. Nothing is frozen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotReady {
    /// Another action has one of the Characters. Never waited for, so two cannot block each other.
    Busy,
    /// The play before the action is not saved in time, or was dropped.
    TryAgain,
}

/// Why the owner disconnects a session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ended {
    /// The session is released, or its unsaved play was dropped and must be loaded again.
    Over,
    /// The hold took too long.
    HeldTooLong,
    /// Another owner has the scope.
    LostRight,
}

/// The experience of one member of a kill, before and after it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExperienceStep {
    pub character: CharacterId,
    pub occurrence: ExperienceRewardOccurrence,
    pub amount: i64,
    pub before: ExperiencePoint,
    pub after: ExperiencePoint,
}

/// Bestiary kills that are stored now. What shows them reads the store.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SavedCredits {
    /// The Character and the race of each kill, once.
    pub kills: BTreeSet<(CharacterId, String)>,
    /// Who completed a race.
    pub completed: BTreeSet<CharacterId>,
}

/// One kind of change, as it waits in the list.
#[derive(Debug, Clone)]
pub enum Change {
    Kill {
        facts: KillFacts,
        steps: Vec<ExperienceStep>,
        /// Dropped with the last copy of an entry that was not saved, and then memory reads the
        /// stored experience again.
        holds: Arc<Vec<Hold>>,
    },
    Training(Box<TrainingChange>),
    Position(PositionValue),
    Conditions(ConditionValue),
    Item(Arc<QueuedItem>),
}

impl Change {
    /// A value of which only the newest matters and from which nobody else can gain.
    const fn is_state(&self) -> bool {
        matches!(self, Self::Position(_) | Self::Conditions(_))
    }

    fn same_kind(&self, other: &Self) -> bool {
        std::mem::discriminant(self) == std::mem::discriminant(other)
    }
}

/// How many entries of each kind, for the line that an operator reads. No names and no values.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Kinds {
    pub kills: usize,
    pub training: usize,
    pub positions: usize,
    pub conditions: usize,
    pub items: usize,
}

impl Kinds {
    pub fn count(&mut self, change: &Change) {
        *match change {
            Change::Kill { .. } => &mut self.kills,
            Change::Training(_) => &mut self.training,
            Change::Position(_) => &mut self.positions,
            Change::Conditions(_) => &mut self.conditions,
            Change::Item(_) => &mut self.items,
        } += 1;
    }
}

impl std::fmt::Display for Kinds {
    /// `kill:2,item:1`, without the kinds that are not there.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut comma = "";
        for (name, count) in [
            ("kill", self.kills),
            ("training", self.training),
            ("position", self.positions),
            ("conditions", self.conditions),
            ("item", self.items),
        ] {
            if count > 0 {
                write!(f, "{comma}{name}:{count}")?;
                comma = ",";
            }
        }
        Ok(())
    }
}

/// The unsaved play of one Channel or Instance.
pub struct ChannelJournal {
    /// `None` while the switch is off. Held only for short, synchronous work.
    pub list: Option<Mutex<List>>,
    pub timing: Timing,
    /// Something is due before its time. One saver waits here.
    wake: Notify,
    /// A save was answered or a freeze ended. Commit-first actions wait here.
    moved: Notify,
}

impl ChannelJournal {
    /// The list of `scope`, empty. `on` is `background_save` of the node's configuration. Without
    /// `rules` the list takes no kill, and its experience is written at once.
    #[must_use]
    pub fn new(
        on: bool,
        scope: RuntimeScopeRefV1,
        generation: ScopeOwnershipGeneration,
        rules: Option<Arc<dyn ExperienceRules>>,
        timing: Timing,
    ) -> Self {
        Self {
            list: on.then(|| Mutex::new(List::new(scope, generation, rules, timing))),
            timing,
            wake: Notify::new(),
            moved: Notify::new(),
        }
    }

    /// What the list did since the last call, and how old its oldest unsaved entry is. `None` while
    /// the switch is off.
    pub fn take_figures(&self) -> Option<Figures> {
        self.lock()
            .map(|mut list| list.take_figures(Instant::now()))
    }

    #[must_use]
    pub const fn is_on(&self) -> bool {
        self.list.is_some()
    }

    pub fn lock(&self) -> Option<MutexGuard<'_, List>> {
        // The list is changed in steps that cannot panic half way.
        self.list
            .as_ref()
            .map(|list| list.lock().unwrap_or_else(PoisonError::into_inner))
    }

    pub fn push(&self, sessions: Vec<SaveSession>, change: Change) -> Result<(), NotRecorded> {
        self.lock()
            .ok_or(NotRecorded::Off)?
            .push(sessions, change, Instant::now())
    }

    /// The experience rules of this list, which `offered` becomes when it has none. `None` when
    /// it has others: a save has one set of rules, so such a kill is written at once.
    pub fn rules_like(
        &self,
        offered: &Arc<dyn ExperienceRules>,
    ) -> Option<Arc<dyn ExperienceRules>> {
        self.lock()?.rules_like(offered)
    }

    /// An ordinary kill: one entry for all its members. `starts` has the experience in memory of
    /// every member with a reward. The answer is what memory holds now, a level-up included.
    /// `gate` keeps that value until the kill is saved, and refuses a start that it does not have.
    ///
    /// Every kill whose transaction records anything else (boss room, Soul War, Primal hazard,
    /// Rotten Blood, a quest objective, a world event, forge or bounty dust), and every kind that
    /// is not known to be ordinary, is a commit-first action instead (design 8.2 rule 6).
    pub fn record_kill(
        &self,
        facts: KillFacts,
        starts: &[(CharacterId, ExperiencePoint)],
        gate: Option<ExperienceGate>,
    ) -> Result<Vec<ExperienceStep>, NotRecorded> {
        let now = Instant::now();
        let mut list = self.lock().ok_or(NotRecorded::Off)?;
        let (scope, generation) = list.scope();
        if !facts.valid(scope, generation) {
            return Err(NotRecorded::Differs);
        }
        let mut steps = Vec::with_capacity(facts.members.len());
        for member in &facts.members {
            let Some((occurrence, amount)) = member.reward else {
                continue;
            };
            let character = member.session.character;
            let before = starts
                .iter()
                .find(|(start, _)| *start == character)
                .map(|(_, point)| *point)
                .ok_or(NotRecorded::Differs)?;
            steps.push(ExperienceStep {
                character,
                occurrence,
                amount,
                before,
                after: list.award(before, amount)?,
            });
        }
        let sessions: Vec<_> = facts.members.iter().map(|member| member.session).collect();
        let mut change = Change::Kill {
            facts,
            steps: steps.clone(),
            holds: Arc::default(),
        };
        if let Some(gate) = gate {
            // A hold that is given back makes memory forget the value, so everything that can
            // refuse is asked first.
            list.may_push(&sessions, &change, now)?;
            if steps
                .iter()
                .any(|step| gate.point(step.character) != Some(step.before))
            {
                return Err(NotRecorded::Differs);
            }
            let taken: Option<Vec<Hold>> = steps
                .iter()
                .map(|step| gate.take_step(step.character, step.before, step.after))
                .collect();
            if let Change::Kill { holds, .. } = &mut change {
                *holds = Arc::new(taken.ok_or(NotRecorded::Differs)?);
            }
        }
        list.push(sessions, change, now)?;
        drop(list);
        if steps
            .iter()
            .any(|step| step.after.level > step.before.level)
        {
            self.save_early();
        }
        Ok(steps)
    }

    /// Skill tries, magic level progress and the stamina that hunting used, from the values of
    /// the last recorded change to the present ones.
    pub fn record_training(
        &self,
        session: SaveSession,
        change: TrainingChange,
    ) -> Result<(), NotRecorded> {
        self.push(vec![session], Change::Training(Box::new(change)))
    }

    /// The place, HP, mana and rest of a living Character on this Channel.
    pub fn record_position(
        &self,
        session: SaveSession,
        value: PositionValue,
    ) -> Result<(), NotRecorded> {
        self.push(vec![session], Change::Position(value))
    }

    /// As [`Self::record_position`], for a movement that may have happened at any time after
    /// `since`: the age that holds play counts from there, not from the collection. It was read
    /// from the running game at `taken`. `false` when the list knows a newer one: this one is no
    /// longer what the player has, and nothing was taken.
    pub fn record_position_since(
        &self,
        session: SaveSession,
        value: PositionValue,
        since: Instant,
        taken: Instant,
    ) -> Result<bool, NotRecorded> {
        self.lock().ok_or(NotRecorded::Off)?.push_since(
            vec![session],
            Change::Position(value),
            Instant::now(),
            since,
            taken,
        )
    }

    /// The oldest value that another writer has to save because the list cannot carry it, or
    /// `None` when all of them are saved. Its age holds play like the age of an entry.
    pub fn unsaved_beside(&self, since: Option<Instant>) {
        if let Some(mut list) = self.lock() {
            list.beside = since;
        }
    }

    /// The conditions, the logout block and the spell cooldowns. `false` as in
    /// [`Self::record_position_since`].
    pub fn record_conditions(
        &self,
        session: SaveSession,
        value: ConditionValue,
    ) -> Result<bool, NotRecorded> {
        let taken = value.taken_at.into();
        self.lock().ok_or(NotRecorded::Off)?.push_taken(
            vec![session],
            Change::Conditions(value),
            Instant::now(),
            taken,
        )
    }

    /// One item action that was planned from the carried items `from` and leaves `after`. It is
    /// answered to the player at once. Every entry of an action comes from here, so the list and
    /// the carried items never differ. [`NotRecorded::Held`] also for an action with values while an
    /// earlier one of the session waits for its own.
    pub fn record_item(
        &self,
        item: QueuedItem,
        from: &Arc<ItemUseInventory>,
        after: ItemUseInventory,
    ) -> Result<(), NotRecorded> {
        self.lock()
            .ok_or(NotRecorded::Off)?
            .push_item(item, from, after, Instant::now())
    }

    /// Whether unsaved play of `session` was dropped. Until its release is committed its memory
    /// shows what is not stored.
    pub fn went_back(&self, session: GameSessionId) -> bool {
        self.lock().is_some_and(|list| list.went_back(session))
    }

    /// A refused save dropped the play of `session`.
    #[cfg(any(test, feature = "test-support"))]
    pub fn drop_play_for_test(&self, session: GameSessionId) {
        if let Some(mut list) = self.lock() {
            list.drop_play_for_test(session);
        }
    }

    /// Whether an item action of `session` still waits for the values of its command, see
    /// [`QueuedItem::with_values`].
    pub fn owes_values(&self, session: GameSessionId) -> bool {
        self.lock().is_some_and(|list| list.owes_values(session))
    }

    /// The item actions of `session` up to `taken` changed no value that is not saved, or the end
    /// of its player writes it.
    pub fn values_came(&self, session: GameSessionId, taken: Instant) {
        if let Some(mut list) = self.lock() {
            list.values_came(session, taken);
        }
        // A save that left the action behind takes it now.
        self.wake.notify_one();
    }

    /// An action beside what the copy of the carried items names: a shot out of the worn quiver, or
    /// the time that a worn item was used up. The caller changes its own copy when this succeeds.
    /// [`NotRecorded::Differs`] while a command or the server may write the stored items of the
    /// session.
    pub fn record_beside(&self, item: QueuedItem) -> Result<(), NotRecorded> {
        self.lock()
            .ok_or(NotRecorded::Off)?
            .push_beside(item, Instant::now())
    }

    /// A command of `session` is about to read or write stored items. Until
    /// [`ChannelJournal::end_command`] no shot is recorded, so nothing that this command moves is
    /// used up under it. Called before the save it waits for.
    pub fn begin_command(&self, session: GameSessionId) {
        if let Some(mut list) = self.lock() {
            list.begin_command(session);
        }
    }

    /// Whether a command of `session` may read or write stored items now.
    pub fn in_command(&self, session: GameSessionId) -> bool {
        self.lock().is_some_and(|list| list.in_command(session))
    }

    /// Whether a command had begun.
    pub fn end_command(&self, session: GameSessionId) -> bool {
        self.lock()
            .is_some_and(|mut list| list.end_command(session))
    }

    /// One loot that was planned from the carried items and the corpse in `from`, and leaves
    /// `after`. As [`ChannelJournal::record_item`]. [`NotRecorded::Differs`] also when another
    /// player took from the corpse since it was planned.
    pub fn record_loot(
        &self,
        item: QueuedItem,
        from: (&Arc<ItemUseInventory>, &Arc<CorpseCopy>),
        after: (ItemUseInventory, CorpseCopy),
    ) -> Result<(), NotRecorded> {
        self.lock()
            .ok_or(NotRecorded::Off)?
            .push_loot(item, from, after, Instant::now())
    }

    /// As [`ChannelJournal::record_loot`] for one action on several corpses: each as it was
    /// planned from, and as the action leaves it.
    pub fn record_quick_loot(
        &self,
        item: QueuedItem,
        carried: (&Arc<ItemUseInventory>, ItemUseInventory),
        corpses: Vec<(Arc<CorpseCopy>, CorpseCopy)>,
    ) -> Result<(), NotRecorded> {
        self.lock()
            .ok_or(NotRecorded::Off)?
            .push_quick_loot(item, carried, corpses, Instant::now())
    }

    /// The corpse of a kill with its loot. Everybody sees it from now on, and its killer may loot
    /// it at once. [`NotRecorded::Differs`] while a writer outside this list works on a corpse.
    pub fn record_kill_corpse(&self, corpse: QueuedItem) -> Result<(), NotRecorded> {
        self.lock()
            .ok_or(NotRecorded::Off)?
            .push_kill_corpse(corpse, Instant::now())
    }

    /// The corpse of a kill that decays by its time alone. Everybody sees it from now on, and it
    /// is never saved unless somebody touches it. `stored`: the corpses that the store has in this
    /// scope, as the caller has just read them.
    pub fn hold_kill_corpse(
        &self,
        corpse: QueuedItem,
        stages: Arc<[CorpseStage]>,
        stored: usize,
    ) -> Result<(), NotRecorded> {
        self.lock().ok_or(NotRecorded::Off)?.hold_kill_corpse(
            corpse,
            stages,
            stored,
            Instant::now(),
        )
    }

    /// The corpses that lie in memory alone.
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn held_corpses(&self) -> Vec<Arc<NewCorpse>> {
        self.lock()
            .map_or_else(Vec::new, |list| list.held_corpses())
    }

    /// How many corpses lie on `cell` in memory alone.
    #[must_use]
    pub fn held_on_cell(&self, cell: &[u8]) -> usize {
        self.lock().map_or(0, |list| list.held_on_cell(cell))
    }

    /// Every corpse that players see and the store does not have. For the comparison with the
    /// whole stored Ground only: it walks all of them.
    #[must_use]
    pub fn corpses_in_memory(&self) -> Vec<[u8; 16]> {
        self.lock()
            .map_or_else(Vec::new, |list| list.corpses_in_memory())
    }

    /// How many corpses lie in memory alone.
    #[must_use]
    pub fn held_corpses_len(&self) -> usize {
        self.lock().map_or(0, |list| list.held_len())
    }

    /// The store has so many corpses in this scope. The caller holds the spell lane.
    pub fn stored_corpses(&self, stored: usize) {
        if let Some(mut list) = self.lock() {
            list.stored_corpses(stored);
        }
    }

    /// What the time did to the corpses that lie in memory alone. The caller shows it.
    #[must_use]
    pub fn age_held_corpses(&self) -> AgedCorpses {
        self.lock().map_or_else(AgedCorpses::default, |mut list| {
            list.age_held(Instant::now())
        })
    }

    /// Before a writer that finds the corpse on a cell by itself: one that lies there in memory
    /// alone is saved. Whether there was one; then the writer tries again.
    pub fn store_corpses_on(&self, cell: &[u8]) -> bool {
        let there = self
            .lock()
            .is_some_and(|mut list| list.store_held_on(cell, Instant::now()));
        if there {
            self.wake.notify_one();
        }
        there
    }

    /// Whether `corpse` lies in memory alone after its killer left. It cannot be saved any more, so
    /// nobody takes from it until it is gone.
    #[must_use]
    pub fn is_left_behind(&self, corpse: [u8; 16]) -> bool {
        self.lock().is_some_and(|list| list.is_left_behind(corpse))
    }

    /// The corpses that are not saved. The stored rows do not have them, so whoever compares the
    /// runtime with the stored Ground, or counts what lies there, adds them.
    #[must_use]
    pub fn unsaved_corpses(&self) -> Vec<Arc<NewCorpse>> {
        self.lock()
            .map_or_else(Vec::new, |list| list.unsaved_corpses())
    }

    /// What the corpse holds now, unsaved loot included. `None` when memory does not know it.
    #[must_use]
    pub fn corpse(&self, corpse: [u8; 16]) -> Option<Arc<CorpseCopy>> {
        self.lock()?.corpse(corpse)
    }

    /// Whether everybody may loot this known corpse now, and not only its owner.
    #[must_use]
    pub fn corpse_is_free(&self, corpse: [u8; 16]) -> bool {
        self.lock()
            .is_some_and(|list| list.is_free(corpse, Instant::now()))
    }

    /// Whether loot may be answered from memory now. Not while a writer of all corpses waits.
    #[must_use]
    pub fn may_loot(&self) -> bool {
        self.lock()
            .is_some_and(|list| list.may_loot(Instant::now()))
    }

    /// Start a read of a stored corpse. `None` while loot from it is unsaved, or while a writer
    /// outside this list works on a corpse.
    #[must_use]
    pub fn begin_corpse_read(&self, corpse: [u8; 16]) -> Option<CorpseRead> {
        self.lock()?.begin_corpse_read(corpse).map(CorpseRead)
    }

    /// Keep what the read found. Everybody may loot the corpse from `free` on. `false` when the
    /// corpse may have changed meanwhile.
    pub fn keep_corpse(&self, read: CorpseRead, copy: Arc<CorpseCopy>, free: Instant) -> bool {
        self.lock()
            .is_some_and(|mut list| list.keep_corpse(read.0, copy, free))
    }

    /// Something outside this list is about to change `corpses`: a decay, a sweep, a skinning, or
    /// a player who loots without memory. Their copies go, and no corpse is read while the answer
    /// lives.
    ///
    /// `None`: a player was shown loot from them that is not saved. Nothing may be written then.
    /// The save comes early; try again on the next turn, or wait with
    /// [`ChannelJournal::loot_saved`]. Nobody waits here, so a caller may hold the lane.
    pub fn write_corpses(&self, corpses: Corpses<'_>) -> Option<CorpseWrite<'_>> {
        let Some(mut list) = self.lock() else {
            return Some(CorpseWrite(None));
        };
        let begun = list.begin_corpse_write(corpses, Instant::now());
        drop(list);
        if !begun {
            self.wake.notify_one();
            return None;
        }
        Some(CorpseWrite(Some(self)))
    }

    /// Store those of `corpses` that lie in memory alone, each for itself. The answer is the ones
    /// that have a place in the store now.
    pub fn store_corpses(&self, corpses: &[[u8; 16]]) -> Vec<[u8; 16]> {
        let Some(mut list) = self.lock() else {
            return corpses.to_vec();
        };
        let now = Instant::now();
        let stored = |corpse: &[u8; 16]| list.store_held(&[*corpse], now).is_ok();
        corpses.iter().copied().filter(stored).collect()
    }

    /// Wait until all loot from `corpses` that is unsaved now is saved. `false` when it is not by
    /// `deadline`. The caller holds no lane: the save of loot needs it.
    pub async fn loot_saved(&self, corpses: Corpses<'_>, deadline: Instant) -> bool {
        let Some(until) = self.lock().map(|mut list| {
            // A corpse that lies in memory alone is stored first.
            if let Corpses::These(ids) = corpses
                && list.store_held(ids, Instant::now()).is_err()
            {
                return None;
            }
            let until = list.last_loot(corpses);
            if until > 0 {
                list.save_early();
            }
            Some(until)
        }) else {
            return true;
        };
        let Some(until) = until else {
            return false;
        };
        self.wake.notify_one();
        let reached = self.until(|list| match corpses {
            Corpses::These(ids) => list.reached_by(until, &[], ids),
            Corpses::Any => list.reached(until, &[]),
        });
        matches!(
            tokio::time::timeout_at(deadline, reached).await,
            Ok(Some(true))
        )
    }

    /// Every item that players dropped and that is not saved on the Ground, oldest first. The
    /// stored rows do not have them, so whoever shows the Ground adds them.
    #[must_use]
    pub fn unsaved_drops(&self) -> Vec<Arc<LoopGroundItem>> {
        self.lock()
            .map_or_else(Vec::new, |list| list.unsaved_drops())
    }

    /// The items that players picked up from the Ground and whose pickup is not saved. The stored
    /// rows may still have them there, so whoever shows the Ground leaves them out.
    #[must_use]
    pub fn unsaved_pickups(&self) -> std::collections::BTreeSet<[u8; 16]> {
        self.lock()
            .map_or_else(Default::default, |list| list.lifted())
    }

    /// Grows when a drop or a pickup that was shown went back, and when the corpse of a kill is
    /// saved. A picture of the Ground with an older number may show an item that is not there, or
    /// miss one.
    #[must_use]
    pub fn drops_lost(&self) -> u64 {
        self.lock().map_or(0, |list| list.drops_lost())
    }

    /// Wait until every drop, pickup and corpse on a cell that `near` accepts is saved.
    /// `false` when it is not by `deadline`. The caller holds no lane: the save of a drop needs
    /// it.
    pub async fn drops_saved(&self, near: impl Fn(&[u8]) -> bool, deadline: Instant) -> bool {
        let until = self.lock().map_or(0, |mut list| {
            let until = list.last_drop(&near);
            if until > 0 {
                list.save_early();
            }
            until
        });
        if until == 0 {
            return true;
        }
        self.wake.notify_one();
        let reached = self.until(|list| list.reached(until, &[]));
        matches!(
            tokio::time::timeout_at(deadline, reached).await,
            Ok(Some(true))
        )
    }

    /// The session in which the Character of `game_session` plays here, if it acted already.
    #[must_use]
    pub fn session_of(&self, game_session: GameSessionId) -> Option<SaveSession> {
        self.lock()?.session_of(game_session)
    }

    /// What `session` carries now, unsaved actions included.
    #[must_use]
    pub fn carried(&self, session: SaveSession) -> Option<Arc<ItemUseInventory>> {
        self.lock()?.carried(session)
    }

    /// Start a read of the carried items in the database. `None` while something of the Character
    /// is unsaved or frozen: the database is behind then, so wait with
    /// [`ChannelJournal::items_saved`] or [`ChannelJournal::thawed`] first.
    #[must_use]
    pub fn begin_carried_read(&self, session: SaveSession) -> Option<CarriedRead> {
        let read = self.lock()?.begin_carried_read(session)?;
        Some(CarriedRead { session, read })
    }

    /// Keep what the read found. `false` when the carried items may have changed meanwhile; read
    /// again then.
    pub fn keep_carried(&self, read: CarriedRead, inventory: Arc<ItemUseInventory>) -> bool {
        self.keep_carried_up_to(read, inventory, None)
    }

    /// As [`ChannelJournal::keep_carried`], with the most that these items may weigh. Both were
    /// read after `read` began.
    pub fn keep_carried_up_to(
        &self,
        read: CarriedRead,
        inventory: Arc<ItemUseInventory>,
        limit: Option<u64>,
    ) -> bool {
        self.lock()
            .is_some_and(|mut list| list.keep_carried(read.session, read.read, inventory, limit))
    }

    /// What `session` carries now and the most that it may weigh, if memory knows both.
    #[must_use]
    pub fn carried_with_limit(&self, session: SaveSession) -> Option<(Arc<ItemUseInventory>, u64)> {
        self.lock()?.carried_with_limit(session)
    }

    /// A writer outside this list changed what `character` carries, or may have.
    pub fn forget_carried(&self, character: CharacterId) {
        if let Some(mut list) = self.lock() {
            list.forget_carried(character);
        }
    }

    /// The server is about to change what `session` carries, without a command of its player: a
    /// clock, a death, a creature or a step. Such a writer commits by itself. When the answer is
    /// dropped the copy is read again, so an unknown COMMIT and a cancelled write count as a
    /// write. A writer that knows better says so, see [`CarriedWrite::left_as_known`]. Unless it
    /// overtakes, nothing is planned from memory while the answer lives.
    ///
    /// `None`: an action the player was already shown touches what is written and is not saved.
    /// Nothing may be written then, or that action would be refused and its player thrown back.
    /// Its save comes early; the writer tries again on its next turn. Nobody waits here, so a
    /// caller may hold the lane of the Channel.
    pub fn write_carried(
        &self,
        session: GameSessionId,
        unsaved: Unsaved<'_>,
    ) -> Option<CarriedWrite<'_>> {
        let Some(mut list) = self.lock() else {
            return Some(CarriedWrite {
                journal: self,
                write: None,
            });
        };
        let behind = match unsaved {
            Unsaved::RefuseItems(items) | Unsaved::OvertakeAllBut(items) => {
                list.last_touching(&[], items) > 0
            }
            Unsaved::RefuseAny => list.has_unsaved_items(session),
            Unsaved::Overtake => false,
        };
        if behind {
            list.save_early();
            drop(list);
            self.wake.notify_one();
            return None;
        }
        let alone = !matches!(unsaved, Unsaved::Overtake | Unsaved::OvertakeAllBut(_));
        Some(CarriedWrite {
            journal: self,
            write: Some(list.begin_carried_write(session, alone)),
        })
    }

    /// The items of the actions that no save has reached yet.
    pub fn unsaved_items(&self) -> Vec<[u8; 16]> {
        self.lock()
            .map_or_else(Vec::new, |list| list.unsaved_items())
    }

    /// Whether an item action of `session` is unsaved. Asks for its save.
    pub fn owes_items(&self, session: GameSessionId) -> bool {
        let owes = self.lock().is_some_and(|mut list| {
            let owes = list.has_unsaved_items(session);
            if owes {
                list.save_early();
            }
            owes
        });
        if owes {
            self.wake.notify_one();
        }
        owes
    }

    /// Whether training of `session` is unsaved. Asks for its save.
    pub fn owes_training(&self, session: GameSessionId) -> bool {
        let owes = self.lock().is_some_and(|mut list| {
            let owes = list.has_unsaved_training(session);
            if owes {
                list.save_early();
            }
            owes
        });
        if owes {
            self.wake.notify_one();
        }
        owes
    }

    /// Whether an unsaved action of `session` moves the revision of what it wears.
    pub fn changes_gear(&self, session: GameSessionId) -> bool {
        self.lock()
            .is_some_and(|list| list.has_unsaved_gear(session))
    }

    /// Whether a level of `session` is unsaved. What reads the stored level waits for it, and an
    /// equip too: a save writes its item actions first.
    pub fn owes_level(&self, session: GameSessionId) -> bool {
        self.lock()
            .is_some_and(|list| list.has_unsaved_level(session))
    }

    /// The server changed carried items and does not know whose.
    pub fn forget_all_carried(&self) {
        if let Some(mut list) = self.lock() {
            list.forget_all_carried();
        }
    }

    /// Wait until every unsaved entry of `parties` and `items` is saved, without a freeze. For a
    /// read of stored rows, and for a writer that no Character owns. `false` when they are not
    /// saved by `deadline` or were dropped.
    pub async fn items_saved(
        &self,
        parties: &[SaveSession],
        items: &[[u8; 16]],
        deadline: Instant,
    ) -> bool {
        self.saved_until(
            |list| list.last_touching(parties, items),
            parties,
            items,
            deadline,
        )
        .await
    }

    /// Wait until every unsaved item action of `party` is saved, for a read of what it carries.
    /// Its place and its training change no item, so such a read does not wait for them.
    /// `false` when they are not saved by `deadline` or were dropped.
    pub async fn carried_saved(&self, party: SaveSession, deadline: Instant) -> bool {
        self.saved_until(|list| list.last_item_of(party), &[party], &[], deadline)
            .await
    }

    async fn saved_until(
        &self,
        last: impl FnOnce(&List) -> u64,
        parties: &[SaveSession],
        items: &[[u8; 16]],
        deadline: Instant,
    ) -> bool {
        let Some(until) = self.lock().map(|mut list| {
            let until = last(&list);
            if until > 0 {
                list.save_early();
            }
            until
        }) else {
            return true;
        };
        self.wake.notify_one();
        let reached = self.until(|list| list.reached_by(until, parties, items));
        matches!(
            tokio::time::timeout_at(deadline, reached).await,
            Ok(Some(true))
        )
    }

    /// Save the whole list now instead of at its time, for rare loot, a level-up, a death or a
    /// completed quest. Never one Character alone. Nobody waits for it.
    pub fn save_early(&self) {
        if let Some(mut list) = self.lock() {
            list.save_early();
            drop(list);
            self.wake.notify_one();
        }
    }

    /// How play may go on. Every loop that moves or hurts anybody asks this first.
    #[must_use]
    pub fn play(&self) -> Play {
        self.lock()
            .map_or(Play::Normal, |mut list| list.play(Instant::now()))
    }

    /// Whether the clocks of play still count a hold, see [`Self::end_hold`].
    #[must_use]
    pub fn hold_to_end(&self) -> bool {
        self.lock().is_some_and(|list| list.hold_to_end())
    }

    /// Play goes on. Once per hold: how long everybody stood still, for the clocks of play.
    #[must_use]
    pub fn end_hold(&self) -> Duration {
        self.lock()
            .map_or(Duration::ZERO, |mut list| list.end_hold(Instant::now()))
    }

    /// Whether the time of a stored corpse, from `materialized_at` to `decay_at` by the clock of
    /// the store, is over without the time that play stood still.
    #[must_use]
    pub fn stored_corpse_is_over(&self, times: (i64, i64), database_now: i64) -> bool {
        self.lock().map_or(times.1 <= database_now, |list| {
            list.stored_corpse_is_over(times, database_now, Instant::now())
        })
    }

    /// A place that no look can take is unsaved since `since`: whether to tell it now.
    #[must_use]
    pub fn tells_left_out(&self, since: Instant) -> bool {
        self.lock()
            .is_some_and(|mut list| list.tells_left_out(since, Instant::now()))
    }

    #[must_use]
    pub fn accepts_sessions(&self) -> bool {
        self.lock()
            .is_none_or(|mut list| list.accepts_sessions(Instant::now()))
    }

    /// Why this session must be disconnected, if it must.
    #[must_use]
    pub fn ending(&self, session: SaveSession) -> Option<Ended> {
        self.lock()
            .and_then(|mut list| list.ending(session, Instant::now()))
    }

    /// The receipts of saved training since the last call, for the checkpoints in memory.
    pub fn take_saved_training(&self) -> Vec<SavedTraining> {
        self.lock()
            .map_or_else(Vec::new, |mut list| list.take_trained())
    }

    /// The Bestiary kills that were saved since the last call.
    pub fn take_saved_credits(&self) -> SavedCredits {
        self.lock()
            .map_or_else(SavedCredits::default, |mut list| list.take_credited())
    }

    /// Prepare an action that commits by itself: freeze all `parties`, then save everything that
    /// touches them. Name every session whose stored rows the action reads or changes, both sides
    /// of a trade included. The freeze ends when the answer is dropped, so keep it until the
    /// result of the action is known and memory shows it.
    pub async fn commit_first(
        &self,
        parties: &[SaveSession],
        deadline: Instant,
    ) -> Result<CommitFirst<'_>, NotReady> {
        self.commit_first_on(parties, &[], deadline).await
    }

    /// As [`ChannelJournal::commit_first`], for an action that also reads or changes `items` that
    /// none of its parties carries, such as an item on the floor that another player dropped.
    pub async fn commit_first_on(
        &self,
        parties: &[SaveSession],
        items: &[[u8; 16]],
        deadline: Instant,
    ) -> Result<CommitFirst<'_>, NotReady> {
        if matches!(self.play(), Play::Held | Play::HeldTooLong) {
            return Err(NotReady::TryAgain);
        }
        let ready = self.freeze(parties, items, Freeze::Values)?;
        // An action never builds on play that was dropped before it.
        if ready.saved(deadline).await == Some(true) {
            Ok(ready)
        } else {
            Err(NotReady::TryAgain)
        }
    }

    /// Prepare the end of a session (logout, Channel change, or an end asked for by others):
    /// nothing more enters the list, and what is there is saved, the bodies with loot that lay in
    /// memory alone included: others may still loot them. After the release is committed
    /// call [`CommitFirst::released`]. This also works in a hold, and after a dropped entry.
    pub async fn leave(
        &self,
        session: SaveSession,
        deadline: Instant,
    ) -> Result<CommitFirst<'_>, NotReady> {
        let ready = self.freeze(&[session], &[], Freeze::All)?;
        if ready.saved(deadline).await.is_some() && self.ending(session) != Some(Ended::LostRight) {
            Ok(ready)
        } else {
            Err(NotReady::TryAgain)
        }
    }

    fn freeze(
        &self,
        parties: &[SaveSession],
        items: &[[u8; 16]],
        freeze: Freeze,
    ) -> Result<CommitFirst<'_>, NotReady> {
        let until = match self.lock() {
            Some(mut list) => {
                let until = list.freeze(parties, items, freeze, Instant::now());
                if until.is_some() {
                    list.save_early();
                }
                drop(list);
                until
            }
            None => Some(0),
        };
        self.wake.notify_one();
        let until = until.ok_or(NotReady::Busy)?;
        Ok(CommitFirst {
            journal: self,
            parties: parties.to_vec(),
            items: items.to_vec(),
            until,
        })
    }

    fn thaw(&self, parties: &[SaveSession]) {
        if let Some(mut list) = self.lock() {
            list.thaw(parties);
            drop(list);
            self.moved.notify_waiters();
        }
    }

    /// Wait until no commit-first action has any of `parties`.
    pub async fn thawed(&self, parties: &[SaveSession]) {
        self.until(|list| (!list.is_frozen(parties)).then_some(()))
            .await;
    }

    /// Wait until `ready` has an answer. It looks again after every save and every thaw.
    pub async fn until<T>(&self, ready: impl Fn(&List) -> Option<T>) -> Option<T> {
        loop {
            let mut moved = std::pin::pin!(self.moved.notified());
            // Registered before the look, so nothing between the two is missed.
            moved.as_mut().enable();
            if let Some(answer) = ready(&*self.lock()?) {
                return Some(answer);
            }
            moved.await;
        }
    }

    /// Until nothing waits and no save is under way: a saver may be dropped now without a stop,
    /// which would close the list.
    #[cfg(any(test, feature = "test-support"))]
    pub async fn all_saved(&self) {
        let _ = self.until(|list| (list.unsaved() == 0).then_some(())).await;
    }
}

/// What a writer of the server does about recorded actions that are not saved yet.
#[derive(Debug, Clone, Copy)]
pub enum Unsaved<'a> {
    /// Write nothing while an action on one of these items is unsaved.
    RefuseItems(&'a [[u8; 16]]),
    /// Write nothing while any item action of the Character is unsaved.
    RefuseAny,
    /// Write in any case, while the player goes on from memory. Only for items that no action in
    /// memory touches, or when the unsaved actions were saved just before.
    Overtake,
    /// As [`Self::Overtake`], but write nothing while an action on one of these items is unsaved.
    OvertakeAllBut(&'a [[u8; 16]]),
}

/// A writer of the server changes carried items while this lives. See
/// [`ChannelJournal::write_carried`].
#[must_use]
pub struct CarriedWrite<'a> {
    pub journal: &'a ChannelJournal,
    /// The number of the write. Absent while the list is off, and once it is told.
    pub write: Option<u64>,
}

impl CarriedWrite<'_> {
    /// The write is settled and changed nothing that the copy holds: which items there are, where
    /// they are, and how many. The next action goes on from memory.
    pub fn left_as_known(mut self) {
        self.end(|_| false);
    }

    /// The write is settled and changed the count of `item`, which the copy may hold.
    pub fn changed_only(mut self, item: [u8; 16]) {
        self.end(|known| known.holds(item));
    }

    pub fn end(&mut self, changed: impl FnOnce(&ItemUseInventory) -> bool) {
        if let Some(write) = self.write.take()
            && let Some(mut list) = self.journal.lock()
        {
            list.end_carried_write(write, changed);
        }
    }
}

impl Drop for CarriedWrite<'_> {
    fn drop(&mut self) {
        self.end(|_| true);
    }
}

/// The corpses that a writer outside the list changes.
#[derive(Debug, Clone, Copy)]
pub enum Corpses<'a> {
    /// The ones that are, or that hold, one of these items.
    These(&'a [[u8; 16]]),
    /// The writer finds out itself which ones.
    Any,
}

/// A writer outside the list changes corpses while this lives. See
/// [`ChannelJournal::write_corpses`].
#[must_use]
pub struct CorpseWrite<'a>(pub Option<&'a ChannelJournal>);

impl CorpseWrite<'_> {
    /// For a scope without a list.
    pub const fn unlisted() -> Self {
        Self(None)
    }
}

impl Drop for CorpseWrite<'_> {
    fn drop(&mut self) {
        if let Some(mut list) = self.0.and_then(ChannelJournal::lock) {
            list.end_corpse_write();
        }
    }
}

/// A read of a corpse on its way. See [`ChannelJournal::begin_corpse_read`].
#[derive(Debug)]
#[must_use]
pub struct CorpseRead(pub u64);

/// A read of carried items on its way. See [`ChannelJournal::begin_carried_read`].
#[derive(Debug)]
#[must_use]
pub struct CarriedRead {
    pub session: SaveSession,
    pub read: u64,
}

/// The Characters of a commit-first action stand still while this lives.
#[must_use]
pub struct CommitFirst<'a> {
    pub journal: &'a ChannelJournal,
    pub parties: Vec<SaveSession>,
    pub items: Vec<[u8; 16]>,
    pub until: u64,
}

impl CommitFirst<'_> {
    /// `None` when the play before the action is not settled by `deadline`, else whether all of it
    /// is saved.
    pub async fn saved(&self, deadline: Instant) -> Option<bool> {
        if !self.journal.is_on() {
            return Some(true);
        }
        let reached = self
            .journal
            .until(|list| list.reached_by(self.until, &self.parties, &self.items));
        tokio::time::timeout_at(deadline, reached).await.ok()?
    }

    /// The release of `session` is committed. A late change of it is refused from now on.
    pub fn released(self, session: SaveSession) {
        if let Some(mut list) = self.journal.lock() {
            list.released(session);
        }
    }

    /// The result of the action is not known although its command is over. The freeze goes on
    /// until the answer is dropped, by whoever finds the result out. `journal` is the one that
    /// froze the parties.
    pub fn keep(mut self, journal: &Arc<ChannelJournal>) -> KeptFreeze {
        KeptFreeze {
            journal: Arc::clone(journal),
            parties: std::mem::take(&mut self.parties),
        }
    }
}

/// The freeze of a [`CommitFirst`] whose command ended before its result was known.
#[must_use]
pub struct KeptFreeze {
    pub journal: Arc<ChannelJournal>,
    pub parties: Vec<SaveSession>,
}

impl Drop for KeptFreeze {
    fn drop(&mut self) {
        self.journal.thaw(&self.parties);
    }
}

impl Drop for CommitFirst<'_> {
    fn drop(&mut self) {
        self.journal.thaw(&self.parties);
    }
}

/// UUIDv7 bytes for a save or a receipt.
pub fn new_id() -> Option<[u8; 16]> {
    let mut bytes = SecureIdentifiers::random::<16>()?;
    bytes[6] = (bytes[6] & 15) | 0x70;
    bytes[8] = (bytes[8] & 63) | 0x80;
    Some(bytes)
}
