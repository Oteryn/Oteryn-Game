//! The ordered list itself: what happened and is not saved yet. No lock, no clock, no database.
//!
//! The rule every function here keeps: what is durable is a prefix of the list. An entry may
//! touch several Characters and is saved for all of them or for none. The one exception is a
//! refused entry, which goes together with everything after it that could depend on it.
use super::{Change, Ended, NotRecorded, Play, Timing};
use crate::domain::CharacterId;
use crate::durability::channel_batch::{
    ChannelBatch, ChannelBatchId, CharacterSave, ExperienceGroup, ExperiencePoint, ExperienceRules,
    MAX_BATCH_CHARACTERS, MAX_BATCH_KILLS, SaveOutcome, SaveRefusal, SaveRefusalReason,
    SaveSession, SavedTraining,
};
use crate::durability::character_progression::ExperienceRewardOccurrence;
use crate::foundation::{RuntimeScopeRefV1, ScopeOwnershipGeneration};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;
use tokio::time::Instant;

/// The most entries of one save. A longer list is saved in several, each a prefix.
pub(super) const MAX_RUN: usize = 512;
/// The most entries that may wait. The clock stops play long before; this bounds the memory.
pub(super) const MAX_WAITING: usize = 20_000;

/// One thing that happened, with every Character it touches.
#[derive(Debug, Clone)]
pub(super) struct Entry {
    number: u64,
    /// When the oldest value in this entry was shown to a player.
    born: Instant,
    sessions: Vec<SaveSession>,
    change: Change,
}

impl Entry {
    fn touches(&self, characters: &BTreeSet<CharacterId>) -> bool {
        self.sessions
            .iter()
            .any(|session| characters.contains(&session.character))
    }
}

/// How much of a Character stands still.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Freeze {
    /// A commit-first action. HP, conditions and position go on; no action decides from them.
    Values,
    /// The session ends. Nothing of it may enter the list any more.
    All,
}

/// What the unsaved entries of a Character agree on.
#[derive(Debug, Clone, Copy)]
struct Tail {
    session: SaveSession,
    /// The newest entry that touches the Character.
    number: u64,
    experience: Option<ExperiencePoint>,
}

/// The last session of a Character. It outlives its entries, so that a late value of an older
/// session never stands beside the play of the new one.
#[derive(Debug, Clone, Copy)]
struct Newest {
    session: SaveSession,
    /// It was released, or its play went back.
    ended: bool,
}

/// A save on its way. A resend passes the same batch again.
struct Flight {
    entries: Vec<Entry>,
    batch: Arc<ChannelBatch>,
    /// The unnamed refusal of this save was answered with one repeat already.
    repeated: bool,
}

/// What the answer to a save changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Settled {
    Saved {
        entries: usize,
    },
    /// Send the same save again.
    Again,
    /// Smaller saves follow, to find the entry that is refused.
    Halved,
    Dropped {
        characters: Vec<CharacterId>,
        entries: usize,
        reason: SaveRefusalReason,
    },
    LostRight,
}

pub(super) struct List {
    scope: RuntimeScopeRefV1,
    generation: ScopeOwnershipGeneration,
    rules: Arc<dyn ExperienceRules>,
    timing: Timing,
    /// The number of the next entry.
    next: u64,
    /// Every entry up to this one is saved or dropped.
    settled: u64,
    /// The number of the last committed save.
    saved_batch: u64,
    waiting: VecDeque<Entry>,
    flight: Option<Flight>,
    tails: BTreeMap<CharacterId, Tail>,
    /// The newest session of every Character that was here.
    newest: BTreeMap<CharacterId, Newest>,
    /// Characters of a commit-first action, with what of theirs may not change meanwhile.
    frozen: BTreeMap<CharacterId, Freeze>,
    /// While a refused save is taken apart: the last entry of it.
    suspect: Option<u64>,
    trained: BTreeMap<CharacterId, SavedTraining>,
    drops: VecDeque<Instant>,
    held_since: Option<Instant>,
    resume_at: Option<Instant>,
    early: bool,
    stopping: bool,
    lost: bool,
}

impl List {
    pub(super) fn new(
        scope: RuntimeScopeRefV1,
        generation: ScopeOwnershipGeneration,
        rules: Arc<dyn ExperienceRules>,
        timing: Timing,
    ) -> Self {
        Self {
            scope,
            generation,
            rules,
            timing,
            next: 1,
            settled: 0,
            saved_batch: 0,
            waiting: VecDeque::new(),
            flight: None,
            tails: BTreeMap::new(),
            newest: BTreeMap::new(),
            frozen: BTreeMap::new(),
            suspect: None,
            trained: BTreeMap::new(),
            drops: VecDeque::new(),
            held_since: None,
            resume_at: None,
            early: false,
            stopping: false,
            lost: false,
        }
    }

    /// The store told the number of the last save of this owner.
    pub(super) const fn opened(&mut self, saved_batch: u64) {
        self.saved_batch = saved_batch;
    }

    pub(super) const fn scope(&self) -> (RuntimeScopeRefV1, ScopeOwnershipGeneration) {
        (self.scope, self.generation)
    }

    /// Add one change of these sessions. Nothing is added unless all of them may go on.
    pub(super) fn push(
        &mut self,
        sessions: Vec<SaveSession>,
        change: Change,
        now: Instant,
    ) -> Result<(), NotRecorded> {
        self.may_push(&sessions, &change, now)?;
        // A newer value of the same kind takes the place of the one that still waits. It goes
        // to the end, so that no prefix holds a value from after its last entry.
        let mut born = now;
        if change.is_state()
            && let [session] = sessions.as_slice()
            && let Some(index) = self.waiting.iter().rposition(|entry| {
                entry.change.same_kind(&change) && entry.sessions.first() == Some(session)
            })
            && let Some(older) = self.waiting.remove(index)
        {
            born = older.born;
        }
        let number = self.next;
        self.next += 1;
        for session in &sessions {
            self.newest.insert(
                session.character,
                Newest {
                    session: *session,
                    ended: false,
                },
            );
            let tail = self.tails.entry(session.character).or_insert(Tail {
                session: *session,
                number,
                experience: None,
            });
            tail.number = number;
            if let Change::Kill { steps, .. } = &change
                && let Some(step) = steps
                    .iter()
                    .find(|step| step.character == session.character)
            {
                tail.experience = Some(step.after);
            }
        }
        self.waiting.push_back(Entry {
            number,
            born,
            sessions,
            change,
        });
        Ok(())
    }

    fn may_push(
        &mut self,
        sessions: &[SaveSession],
        change: &Change,
        now: Instant,
    ) -> Result<(), NotRecorded> {
        if self.stopping || self.lost {
            return Err(NotRecorded::Closed);
        }
        if matches!(self.play(now), Play::Held | Play::HeldTooLong) {
            return Err(NotRecorded::Held);
        }
        if self.unsaved() >= MAX_WAITING {
            return Err(NotRecorded::Full);
        }
        for session in sessions {
            if self.is_ended(*session) {
                return Err(NotRecorded::Ended);
            }
            match self.frozen.get(&session.character) {
                Some(Freeze::All) => return Err(NotRecorded::Frozen),
                Some(Freeze::Values) if !change.is_state() => return Err(NotRecorded::Frozen),
                _ => {}
            }
            if self
                .tails
                .get(&session.character)
                .is_some_and(|tail| tail.session != *session)
            {
                return Err(NotRecorded::Differs);
            }
        }
        if let Change::Kill { facts, steps } = change
            && (steps.iter().any(|step| {
                self.tails
                    .get(&step.character)
                    .and_then(|tail| tail.experience)
                    .is_some_and(|known| known != step.before)
            }) || self.entries().any(|entry| {
                matches!(&entry.change, Change::Kill { facts: known, .. }
                    if known.death_key == facts.death_key)
            }))
        {
            return Err(NotRecorded::Differs);
        }
        // Training continues the training that waits, so that a save can join them.
        if let (Change::Training(next), [session]) = (change, sessions)
            && self
                .entries()
                .filter_map(|entry| match &entry.change {
                    Change::Training(known) if entry.sessions.first() == Some(session) => {
                        Some(known)
                    }
                    _ => None,
                })
                .last()
                .is_some_and(|known| known.then(next).is_none())
        {
            return Err(NotRecorded::Differs);
        }
        Ok(())
    }

    pub(super) fn award(
        &self,
        from: ExperiencePoint,
        amount: i64,
    ) -> Result<ExperiencePoint, NotRecorded> {
        self.rules
            .award(from, amount)
            .map_err(|_| NotRecorded::Differs)
    }

    fn entries(&self) -> impl Iterator<Item = &Entry> {
        self.flight
            .iter()
            .flat_map(|flight| &flight.entries)
            .chain(&self.waiting)
    }

    pub(super) fn unsaved(&self) -> usize {
        self.waiting.len()
            + self
                .flight
                .as_ref()
                .map_or(0, |flight| flight.entries.len())
    }

    /// The play went back for this session, or the whole list was thrown away.
    pub(super) fn is_ended(&self, session: SaveSession) -> bool {
        self.lost
            || self.newest.get(&session.character).is_some_and(|newest| {
                newest.session.lease_generation > session.lease_generation
                    || (newest.ended && newest.session == session)
            })
    }

    /// `session` is over. A newer one of the same Character is not.
    fn end(&mut self, session: SaveSession) {
        if !self.is_ended(session) {
            self.newest.insert(
                session.character,
                Newest {
                    session,
                    ended: true,
                },
            );
        }
    }

    pub(super) fn save_early(&mut self) {
        self.early = true;
    }

    /// Start of a planned stop: nothing new, then everything is saved.
    pub(super) const fn stop(&mut self) {
        self.stopping = true;
    }

    /// When the next save starts, if the last one started at `last`.
    pub(super) fn due(&self, last: Instant) -> Instant {
        let more = self.waiting.len() > MAX_RUN;
        if self.flight.is_some() || self.early || self.stopping || self.suspect.is_some() || more {
            last
        } else {
            last + self.timing.save
        }
    }

    /// How play may go on. The clock is the age of the oldest thing that is not saved.
    pub(super) fn play(&mut self, now: Instant) -> Play {
        let age = self
            .entries()
            .map(|entry| entry.born)
            .min()
            .map_or(std::time::Duration::ZERO, |born| {
                now.saturating_duration_since(born)
            });
        if age >= self.timing.hold {
            let since = *self.held_since.get_or_insert(now);
            self.resume_at = None;
            return if now.saturating_duration_since(since) >= self.timing.disconnect {
                Play::HeldTooLong
            } else {
                Play::Held
            };
        }
        if self.held_since.take().is_some() {
            self.resume_at = Some(now + self.timing.countdown);
        }
        if self.resume_at.is_some_and(|resume| now < resume) {
            return Play::Held;
        }
        self.resume_at = None;
        if age >= self.timing.brake {
            Play::Brake
        } else {
            Play::Normal
        }
    }

    /// A new session may enter: no brake and fewer than three dropped entries in ten minutes.
    pub(super) fn accepts_sessions(&mut self, now: Instant) -> bool {
        while self
            .drops
            .front()
            .is_some_and(|drop| now.saturating_duration_since(*drop) > self.timing.drop_window)
        {
            self.drops.pop_front();
        }
        !self.lost && !self.stopping && self.drops.len() < 3 && self.play(now) == Play::Normal
    }

    /// Freeze all of `characters` or none. The answer is the entry to wait for: the last one that
    /// touches any of them. Saves are prefixes, so with it everything is saved that these
    /// Characters could have from anybody else.
    pub(super) fn freeze(&mut self, parties: &[SaveSession], freeze: Freeze) -> Option<u64> {
        if self.lost || self.is_frozen(parties) {
            return None;
        }
        let characters: BTreeSet<_> = parties.iter().map(|party| party.character).collect();
        self.frozen
            .extend(characters.iter().map(|character| (*character, freeze)));
        Some(
            self.entries()
                .filter(|entry| entry.touches(&characters))
                .map(|entry| entry.number)
                .max()
                .unwrap_or(0),
        )
    }

    pub(super) fn thaw(&mut self, parties: &[SaveSession]) {
        for party in parties {
            self.frozen.remove(&party.character);
        }
    }

    pub(super) fn is_frozen(&self, parties: &[SaveSession]) -> bool {
        parties
            .iter()
            .any(|party| self.frozen.contains_key(&party.character))
    }

    /// The session is released. A late value of it finds the door closed.
    pub(super) fn released(&mut self, session: SaveSession) {
        self.end(session);
    }

    /// `None` while the entry waits, then whether the play of all `parties` still stands.
    pub(super) fn reached(&self, number: u64, parties: &[SaveSession]) -> Option<bool> {
        if self.lost {
            return Some(false);
        }
        (self.settled >= number).then(|| parties.iter().all(|party| !self.is_ended(*party)))
    }

    /// The receipts of saved training, once.
    pub(super) fn take_trained(&mut self) -> Vec<SavedTraining> {
        std::mem::take(&mut self.trained).into_values().collect()
    }

    /// The save to send now: the one on its way, or the next prefix. `None` when nothing waits
    /// or no identifier could be made.
    pub(super) fn cut(
        &mut self,
        new_id: &mut dyn FnMut() -> Option<[u8; 16]>,
    ) -> Option<Arc<ChannelBatch>> {
        if let Some(flight) = &self.flight {
            return Some(Arc::clone(&flight.batch));
        }
        if self.lost {
            return None;
        }
        let count = self.run_length();
        if count == 0 {
            self.early = false;
            return None;
        }
        let batch = Arc::new(self.fold(count, new_id)?);
        // An early save covers the list of this moment; what is left goes directly after it.
        self.early = self.early && count < self.waiting.len();
        self.flight = Some(Flight {
            entries: self.waiting.drain(..count).collect(),
            batch: Arc::clone(&batch),
            repeated: false,
        });
        Some(batch)
    }

    /// How many entries the next save takes.
    fn run_length(&mut self) -> usize {
        let mut limit = MAX_RUN;
        if let Some(last) = self.suspect {
            let suspects = self
                .waiting
                .iter()
                .take_while(|entry| entry.number <= last)
                .count();
            if suspects == 0 {
                self.suspect = None;
            } else {
                limit = suspects.div_ceil(2).min(MAX_RUN);
            }
        }
        let (mut characters, mut kills, mut count) = (BTreeSet::new(), 0, 0);
        for entry in self.waiting.iter().take(limit) {
            characters.extend(entry.sessions.iter().map(|session| session.character));
            kills += usize::from(matches!(entry.change, Change::Kill { .. }));
            if characters.len() > MAX_BATCH_CHARACTERS || kills > MAX_BATCH_KILLS {
                break;
            }
            count += 1;
        }
        count
    }

    /// The first `count` waiting entries as one save.
    fn fold(
        &self,
        count: usize,
        new_id: &mut dyn FnMut() -> Option<[u8; 16]>,
    ) -> Option<ChannelBatch> {
        let mut characters: BTreeMap<CharacterId, CharacterSave> = BTreeMap::new();
        let mut kills = Vec::new();
        for entry in self.waiting.iter().take(count) {
            for session in &entry.sessions {
                characters
                    .entry(session.character)
                    .or_insert_with(|| CharacterSave::new(*session));
            }
            let own = entry
                .sessions
                .first()
                .and_then(|session| characters.get_mut(&session.character));
            match &entry.change {
                Change::Kill { facts, steps } => {
                    for step in steps {
                        let save = characters.get_mut(&step.character)?;
                        if let Some(group) = &mut save.experience {
                            group.after = step.after;
                            group.rewards.push((step.occurrence, step.amount));
                        } else {
                            save.experience = Some(ExperienceGroup {
                                occurrence: ExperienceRewardOccurrence::from_bytes(new_id()?)
                                    .ok()?,
                                before: step.before,
                                after: step.after,
                                rewards: vec![(step.occurrence, step.amount)],
                            });
                        }
                    }
                    kills.push(facts.clone());
                }
                Change::Training(change) => {
                    let save = own?;
                    // `push` checked that they join.
                    save.training = Some(match &save.training {
                        Some(before) => before.then(change).unwrap_or_else(|| change.clone()),
                        None => change.clone(),
                    });
                }
                Change::Position(value) => own?.position = Some(value.clone()),
                Change::Conditions(value) => own?.conditions = Some(value.clone()),
            }
        }
        Some(ChannelBatch {
            scope: self.scope,
            generation: self.generation,
            number: self.saved_batch.checked_add(1)?,
            id: ChannelBatchId::from_bytes(new_id()?).ok()?,
            rules: Some(Arc::clone(&self.rules)),
            characters: characters.into_values().collect(),
            kills,
        })
    }

    /// Take the answer to the save on its way.
    pub(super) fn settle(&mut self, outcome: SaveOutcome, now: Instant) -> Settled {
        let Some(mut flight) = self.flight.take() else {
            return Settled::Again;
        };
        match outcome {
            SaveOutcome::Saved(saved) | SaveOutcome::AlreadySaved(saved) => {
                self.saved_batch = flight.batch.number;
                self.trained.extend(
                    saved
                        .training
                        .into_iter()
                        .map(|training| (training.character, training)),
                );
                self.advance();
                // Ends a hold at this moment, not when somebody asks next.
                self.play(now);
                Settled::Saved {
                    entries: flight.entries.len(),
                }
            }
            // Whether it was written is not known, so nothing newer may be sent before the same
            // save told it.
            SaveOutcome::Retry | SaveOutcome::Unknown => {
                self.flight = Some(flight);
                Settled::Again
            }
            SaveOutcome::LostRight => {
                self.lose();
                Settled::LostRight
            }
            SaveOutcome::Refused(refusal) => {
                let alone = flight.entries.len() == 1;
                if refusal.characters.is_empty() {
                    // One repeat before anything is taken apart or dropped, because a deadlock
                    // is refused without a name as well.
                    if !flight.repeated && (alone || self.suspect.is_none()) {
                        flight.repeated = true;
                        self.flight = Some(flight);
                        return Settled::Again;
                    }
                    if !alone {
                        self.suspect = flight.entries.last().map(|entry| entry.number);
                        self.put_back(flight.entries);
                        return Settled::Halved;
                    }
                }
                self.drop_refused(flight, refusal, now)
            }
        }
    }

    fn put_back(&mut self, entries: Vec<Entry>) {
        for entry in entries.into_iter().rev() {
            self.waiting.push_front(entry);
        }
    }

    /// Drop the refused entries and every later entry of every Character they touch, and so on
    /// until nothing is added. What stays never saw a dropped value.
    fn drop_refused(&mut self, flight: Flight, refusal: SaveRefusal, now: Instant) -> Settled {
        let mut touched: BTreeSet<CharacterId> = if refusal.characters.is_empty() {
            flight
                .entries
                .iter()
                .flat_map(|entry| &entry.sessions)
                .map(|session| session.character)
                .collect()
        } else {
            refusal.characters.iter().copied().collect()
        };
        self.put_back(flight.entries);
        let mut dropped = 0;
        let (mut kept, mut sessions) = (VecDeque::new(), BTreeMap::new());
        for entry in self.waiting.drain(..) {
            if entry.touches(&touched) {
                dropped += 1;
                for session in entry.sessions {
                    touched.insert(session.character);
                    sessions.insert(session.character, session);
                }
            } else {
                kept.push_back(entry);
            }
        }
        self.waiting = kept;
        self.suspect = None;
        for character in &touched {
            self.tails.remove(character);
        }
        for session in sessions.into_values() {
            self.end(session);
        }
        self.drops.push_back(now);
        self.advance();
        Settled::Dropped {
            characters: touched.into_iter().collect(),
            entries: dropped,
            reason: refusal.reason,
        }
    }

    /// Entries left the front of the list.
    fn advance(&mut self) {
        self.settled = self
            .waiting
            .front()
            .map_or(self.next, |entry| entry.number)
            .saturating_sub(1);
        let settled = self.settled;
        self.tails.retain(|_, tail| tail.number > settled);
    }

    /// Another owner has this scope: nothing of the list may be written any more.
    pub(super) fn lose(&mut self) {
        self.waiting.clear();
        self.tails.clear();
        self.lost = true;
        self.advance();
    }

    /// The reason to disconnect this session, if there is one.
    pub(super) fn ending(&mut self, session: SaveSession, now: Instant) -> Option<Ended> {
        if self.lost {
            Some(Ended::LostRight)
        } else if self.is_ended(session) {
            Some(Ended::Over)
        } else if self.play(now) == Play::HeldTooLong {
            Some(Ended::HeldTooLong)
        } else {
            None
        }
    }
}
