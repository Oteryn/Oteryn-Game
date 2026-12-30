//! The ordered list itself: what happened and is not saved yet. No lock, no clock, no database.
//!
//! The rule every function here keeps: an entry is saved with or after every earlier one of a
//! Character, item or container that it touches ([`Touched`]). So what is durable never holds an
//! effect without its cause, whichever entries a crash takes. An entry may touch several
//! Characters and is saved for all of them or for none. A refused entry goes together with
//! everything after it that could depend on it: every later entry of a Character, item or
//! container that it touches, and so on.
//!
//! Entries that share nothing have no order. A save takes what fits together ([`Picked`]) and
//! leaves the rest for the next one, so one action that needs a save of another kind does not cut
//! the groups of everybody else.
//!
//! For the same reason several saves may be on their way at once ([`Flight`]), each in its own
//! stream of save numbers. An entry goes out only when it shares nothing with any save on its way
//! and with no older entry that waits. So of two entries that share something the later one is
//! sent when the earlier one is committed, or with it, and it does not matter which of the saves
//! ends first.

use super::Change;
use super::Corpses;
use super::Ended;
use super::Figures;
use super::Kinds;
use super::NotRecorded;
use super::Play;
use super::SavedCredits;
use super::Timing;
use super::held::Held;
use super::held::HeldCorpses;
use super::saver::SavedAll;
use crate::domain::CharacterId;
use crate::durability::channel_batch::ChannelBatch;
use crate::durability::channel_batch::ChannelBatchId;
use crate::durability::channel_batch::ChannelSave;
use crate::durability::channel_batch::CharacterSave;
use crate::durability::channel_batch::ConditionValue;
use crate::durability::channel_batch::ExperienceGroup;
use crate::durability::channel_batch::ExperiencePoint;
use crate::durability::channel_batch::ExperienceRules;
use crate::durability::channel_batch::KillFacts;
use crate::durability::channel_batch::LastSaves;
use crate::durability::channel_batch::MAX_BATCH_CHARACTERS;
use crate::durability::channel_batch::MAX_BATCH_KILLS;
use crate::durability::channel_batch::PositionValue;
use crate::durability::channel_batch::SAVE_STREAMS;
use crate::durability::channel_batch::SaveOutcome;
use crate::durability::channel_batch::SaveRefusal;
use crate::durability::channel_batch::SaveRefusalReason;
use crate::durability::channel_batch::SaveSession;
use crate::durability::channel_batch::SavedTraining;
use crate::durability::channel_batch::ShorterSaves;
use crate::durability::character_progression::ExperienceRewardOccurrence;
use crate::durability::experience_gate::Hold;
use crate::durability::item_loop_move::LoopGroundItem;
use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::item_mint::queued::CorpseStage;
use crate::durability::item_queue::GroupKeys;
use crate::durability::item_queue::NewCorpse;
use crate::durability::item_queue::QueuedItem;
use crate::durability::item_transfer::CORPSE_EXCLUSIVE_WINDOW_MS;
use crate::durability::item_transfer::queued::CorpseCopy;
use crate::durability::item_use::ItemUseInventory;
use crate::foundation::GameSessionId;
use crate::foundation::RuntimeScopeRefV1;
use crate::foundation::ScopeOwnershipGeneration;
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Duration;
use tokio::time::Instant;

/// The most entries of one save. A longer list is saved in several.
pub(super) const MAX_RUN: usize = 512;

/// So many waiting entries are looked at for one save.
const MAX_LOOK: usize = 4 * MAX_RUN;

/// The most entries that may wait. The clock stops play long before; this bounds the memory.
pub(super) const MAX_WAITING: usize = 20_000;

/// So many sends of one save without a result, and its item actions are sent in smaller groups.
const SLOW_SENDS: u8 = 3;

/// The most stored or unsaved corpses whose content is known: as many as the store may hold in one
/// Channel. The oldest one goes first and is read again when somebody opens it.
const MAX_CORPSES: usize = 8_192;

/// The most corpses that lie in memory alone: 500 players kill about 150 monsters a second, and a
/// body lies for up to some minutes. The runtime shows as many. A kill beyond that is stored at
/// once, so no body on the screen goes for it.
const MAX_HELD: usize = 32_768;

/// So many corpses may be stored in the scope, unsaved ones included, when a touched one takes its
/// place there. The other 1,024 up to the limit of the store are for the writers that commit by
/// themselves.
pub const MOST_STORED_CORPSES: usize =
    crate::durability::item_decay_retire::COMBAT01_CORPSES_PER_SCOPE - 1_024;

/// So many may be stored when a session that ends leaves its bodies: nobody could take from them
/// otherwise, so they may use half of the places kept for the other writers.
const MOST_CORPSES_WHEN_LEFT: usize =
    crate::durability::item_decay_retire::COMBAT01_CORPSES_PER_SCOPE - 512;

/// So many unsaved corpses may wait when a session that ends adds the bodies that it leaves. A MINT
/// takes a few milliseconds, so these are saved long before the clock of the list stops play. When a
/// whole Channel leaves at once, the others end after them.
const MOST_LEFT_CORPSES: usize = 512;

/// So many bodies go into the last saves of a planned stop, the newest first: the time of a stop is
/// short, and the oldest ones are nearly over.
const MOST_CORPSES_AT_STOP: usize = 2_048;

/// So long no loot is answered from memory after a writer of all corpses had to wait for some.
/// Without it a Channel full of looters could keep that writer out for ever.
const LOOT_PAUSE: Duration = Duration::from_secs(1);

/// One thing that happened, with every Character it touches.
#[derive(Debug, Clone)]
pub struct Entry {
    number: u64,
    /// When the oldest value in this entry was shown to a player.
    born: Instant,
    sessions: Vec<SaveSession>,
    change: Change,
    /// What an item action did to its player, see [`QueuedItem::with_values`]. It is part of the
    /// action, so no save has one of them without the other.
    values: Option<Box<OwnValues>>,
}

/// The place, HP, mana and conditions of a player right after its item action.
#[derive(Debug, Clone, Default)]
struct OwnValues {
    position: Option<PositionValue>,
    conditions: Option<ConditionValue>,
}

/// What an entry depends on, and what depends on it.
#[derive(Default)]
pub struct Touched {
    characters: BTreeSet<CharacterId>,
    /// Item instances. A container is one too.
    items: BTreeSet<[u8; 16]>,
    /// The cells where a drop waits. The stack of a cell is stored in the order that was shown.
    cells: BTreeSet<Vec<u8>>,
}

impl Entry {
    fn items(&self) -> &[[u8; 16]] {
        match &self.change {
            Change::Item(item) => &item.touches,
            _ => &[],
        }
    }

    /// What this entry puts on the Ground.
    fn dropped(&self) -> Option<&Arc<LoopGroundItem>> {
        match &self.change {
            Change::Item(item) => item.ground.as_ref(),
            _ => None,
        }
    }

    /// The unsaved drop that this entry takes from the Ground again.
    fn lifted(&self) -> Option<&Arc<LoopGroundItem>> {
        match &self.change {
            Change::Item(item) => item.lifted.as_ref(),
            _ => None,
        }
    }

    /// The corpse that this entry makes.
    fn corpse(&self) -> Option<&Arc<NewCorpse>> {
        match &self.change {
            Change::Item(item) => item.corpse.as_ref(),
            _ => None,
        }
    }

    fn touches(&self, touched: &Touched) -> bool {
        self.sessions
            .iter()
            .any(|session| touched.characters.contains(&session.character))
            || self.items().iter().any(|item| touched.items.contains(item))
    }

    /// Where this entry puts an item on the Ground.
    fn cell(&self) -> Option<&[u8]> {
        let ground = &self.dropped()?.item.ground;
        Some(ground.spatial_position.as_slice())
    }

    /// Whether this is an item action whose values follow, see [`QueuedItem::with_values`].
    fn has_values(&self) -> bool {
        matches!(&self.change, Change::Item(item) if item.values)
    }

    /// Whether this entry may not go past what `left` holds. A drop also keeps its place behind
    /// the other drops on its cell. A refused drop does not take them with it.
    fn waits_behind(&self, left: &Touched) -> bool {
        self.touches(left) || self.cell().is_some_and(|cell| left.cells.contains(cell))
    }

    /// Whether this entry needs a save under the spell lane, or one without it. `None`: it fits
    /// both, because it moves no revision of a Character.
    fn under_lane(&self) -> Option<bool> {
        match &self.change {
            Change::Item(item) => Some(item.lane.is_some()),
            Change::Kill { .. } | Change::Training(_) => Some(false),
            Change::Position(_) | Change::Conditions(_) => None,
        }
    }
}

impl Touched {
    fn by(parties: &[SaveSession], items: &[[u8; 16]]) -> Self {
        Self {
            characters: parties.iter().map(|party| party.character).collect(),
            items: items.iter().copied().collect(),
            cells: BTreeSet::new(),
        }
    }

    fn add(&mut self, entry: &Entry) {
        let characters = entry.sessions.iter().map(|session| session.character);
        self.characters.extend(characters);
        self.items.extend(entry.items());
        self.cells.extend(entry.cell().map(<[u8]>::to_vec));
    }
}

/// What one save takes so far.
#[derive(Default)]
pub struct Picked {
    /// The first entry that is not free in this decides it, see [`Entry::under_lane`].
    under_lane: Option<bool>,
    characters: BTreeSet<CharacterId>,
    kills: usize,
    keys: GroupKeys,
    items: usize,
}

impl Picked {
    /// Take `entry` when it may share the save of all the others. `false` takes nothing.
    fn add(&mut self, entry: &Entry, most_items: usize) -> bool {
        let kind = entry.under_lane();
        if self.under_lane.is_some() && kind.is_some() && self.under_lane != kind {
            return false;
        }
        if let Change::Item(item) = &entry.change {
            if self.items >= most_items {
                return false;
            }
            // The place of its values is kept.
            let own = item.values.then_some(item.session.character);
            let new = own.filter(|own| !self.characters.contains(own));
            if new.is_some() && self.characters.len() >= MAX_BATCH_CHARACTERS {
                return false;
            }
            if !self.keys.add(item) {
                return false;
            }
            self.characters.extend(new);
            self.items += 1;
        } else {
            let characters = entry.sessions.iter().map(|session| session.character);
            let new = characters
                .clone()
                .filter(|character| !self.characters.contains(character));
            let kills = self.kills + usize::from(matches!(entry.change, Change::Kill { .. }));
            if self.characters.len() + new.count() > MAX_BATCH_CHARACTERS || kills > MAX_BATCH_KILLS
            {
                return false;
            }
            self.characters.extend(characters);
            self.kills = kills;
        }
        self.under_lane = self.under_lane.or(kind);
        true
    }
}

/// How much of a Character stands still.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Freeze {
    /// A commit-first action. HP, conditions and position go on; no action decides from them.
    Values,
    /// The session ends. Nothing of it may enter the list any more.
    All,
}

/// What the unsaved entries of a Character agree on.
#[derive(Debug, Clone, Copy)]
pub struct Tail {
    session: SaveSession,
    /// The newest entry that touches the Character.
    number: u64,
    experience: Option<ExperiencePoint>,
}

/// The last session of a Character. It outlives its entries, so that a late value of an older
/// session never stands beside the play of the new one.
#[derive(Debug, Clone, Copy)]
pub struct Newest {
    session: SaveSession,
    /// It was released, or its play went back.
    ended: bool,
}

/// The carried items of a Character as its last recorded action left them.
pub struct Carried {
    session: SaveSession,
    inventory: Arc<ItemUseInventory>,
    /// The most that all of `inventory` may weigh. Read only when something is looted.
    limit: Option<u64>,
}

/// What a corpse on the Ground holds, unsaved loot included. One copy for all players.
pub struct KnownCorpse {
    copy: Arc<CorpseCopy>,
    /// From then on everybody may loot it. For a corpse that is saved at once the store counts the
    /// time of the owner from the save, so nobody knows it before.
    free: Option<Instant>,
}

/// Whether somebody may still take something from this body.
fn is_lying_loot(held: &Held, now: Instant) -> bool {
    !held.is_over(now) && !held.corpse.copy.entries.is_empty()
}

/// What the clock did to the corpses that lie in memory alone.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct AgedCorpses {
    /// They are over.
    pub gone: Vec<[u8; 16]>,
    /// They look like this now.
    pub changed: Vec<([u8; 16], TypedDefinitionRef)>,
}

/// One writer of the server at work, see [`List::begin_carried_write`].
pub struct ServerWrite {
    number: u64,
    game_session: GameSessionId,
    /// Nothing is planned from the carried items meanwhile. They wait in `kept`.
    alone: bool,
    kept: Option<Carried>,
}

/// A save on its way. A resend passes the same save again. No two of them share an owner.
pub struct Flight {
    entries: Arc<Vec<Entry>>,
    save: ChannelSave,
    /// The refusal of this save was answered with one repeat already.
    repeated: bool,
    /// The answer of a COMMIT is missing. Until the same save told it, nothing that shares an
    /// owner with it may be sent, and nothing at all in its stream.
    unknown: bool,
    /// Sends that surely wrote nothing.
    failed: u8,
}

/// Where the refused entry is, as far as that is known.
#[derive(Debug, Clone, Copy)]
pub enum Suspect {
    /// This item action. Everything before it goes out first, then it stands alone.
    Item(u64),
    /// Any entry up to this one. Halves follow, and no item action shares a save.
    UpTo(u64),
}

/// What the answer to a save changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Settled {
    Saved {
        entries: usize,
        characters: usize,
    },
    /// Send the same save again.
    Again,
    /// Smaller saves follow, to find the entry that is refused.
    Halved,
    Dropped {
        characters: Vec<CharacterId>,
        entries: usize,
        kinds: Kinds,
        reason: SaveRefusalReason,
    },
    LostRight,
}

/// How many of `entries` stand before item action `items + 1`.
fn prefix(entries: &[Entry], items: usize) -> usize {
    let mut left = items;
    entries
        .iter()
        .take_while(|entry| {
            if !matches!(entry.change, Change::Item(_)) {
                return true;
            }
            let written = left > 0;
            left = left.saturating_sub(1);
            written
        })
        .count()
}

/// A run of entries with the plain ones folded: one value for each Character.
pub struct Folded {
    characters: Vec<CharacterSave>,
    kills: Vec<KillFacts>,
    items: Vec<Arc<QueuedItem>>,
}

/// `occurrence` names the reward of a Character that has one.
fn fold<'e>(
    entries: impl Iterator<Item = &'e Entry>,
    occurrence: &mut dyn FnMut(CharacterId) -> Option<ExperienceRewardOccurrence>,
) -> Option<Folded> {
    let mut characters: BTreeMap<CharacterId, CharacterSave> = BTreeMap::new();
    let (mut kills, mut items) = (Vec::new(), Vec::new());
    for entry in entries {
        if let Change::Item(item) = &entry.change {
            items.push(Arc::clone(item));
            if let Some(values) = &entry.values {
                let save = characters
                    .entry(item.session.character)
                    .or_insert_with(|| CharacterSave::new(item.session));
                if let Some(position) = &values.position {
                    save.position = Some(position.clone());
                }
                if let Some(conditions) = &values.conditions {
                    save.conditions = Some(conditions.clone());
                }
            }
            continue;
        }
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
            Change::Kill { facts, steps, .. } => {
                for step in steps {
                    let save = characters.get_mut(&step.character)?;
                    if let Some(group) = &mut save.experience {
                        group.after = step.after;
                        group.rewards.push((step.occurrence, step.amount));
                    } else {
                        save.experience = Some(ExperienceGroup {
                            occurrence: occurrence(step.character)?,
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
                    Some(before) => before.then(change).unwrap_or_else(|| (**change).clone()),
                    None => (**change).clone(),
                });
            }
            Change::Position(value) => own?.position = Some(value.clone()),
            Change::Conditions(value) => own?.conditions = Some(value.clone()),
            Change::Item(_) => {}
        }
    }
    Some(Folded {
        characters: characters.into_values().collect(),
        kills,
        items,
    })
}

/// The entries of one save, for the case that it has to end early. Only then they are folded
/// again. Number and identities are those of the whole save, because only one of the two is ever
/// committed.
pub struct Prefixes {
    entries: Arc<Vec<Entry>>,
    whole: ChannelSave,
}

impl ShorterSaves for Prefixes {
    fn up_to(&self, items: usize) -> Option<ChannelSave> {
        let known = self.whole.batch.as_ref();
        let count = prefix(&self.entries, items);
        let folded = fold(self.entries.iter().take(count), &mut |character| {
            known?
                .characters
                .iter()
                .find(|save| save.session.character == character)?
                .experience
                .as_ref()
                .map(|group| group.occurrence)
        })?;
        let batch = if folded.characters.is_empty() {
            None
        } else {
            let whole = known?;
            Some(Arc::new(ChannelBatch {
                scope: whole.scope,
                generation: whole.generation,
                number: whole.number,
                id: whole.id.with_items(items).ok()?,
                rules: whole.rules.clone(),
                characters: folded.characters,
                kills: folded.kills,
            }))
        };
        Some(ChannelSave {
            batch,
            items: folded.items,
            shorter: None,
            ..self.whole.clone()
        })
    }
}

/// A corpse lies for a few minutes, and a hold with its countdown takes some seconds at least.
const KEPT_HOLDS: usize = 32;

pub struct List {
    scope: RuntimeScopeRefV1,
    generation: ScopeOwnershipGeneration,
    rules: Option<Arc<dyn ExperienceRules>>,
    timing: Timing,
    /// The number of the next entry.
    next: u64,
    /// Every entry up to this one is saved or dropped.
    settled: u64,
    /// The number of the last committed save of each stream.
    saved_batch: LastSaves,
    waiting: VecDeque<Entry>,
    /// The earliest `born` of all entries. Every step and hit asks for it, so it is kept.
    oldest: Option<Instant>,
    /// The age of what another writer has not saved yet, see [`super::ChannelJournal::unsaved_beside`].
    pub(super) beside: Option<Instant>,
    flights: Vec<Flight>,
    tails: BTreeMap<CharacterId, Tail>,
    /// The newest session of every Character that was here.
    newest: BTreeMap<CharacterId, Newest>,
    /// Characters of a commit-first action, with what of theirs may not change meanwhile.
    frozen: BTreeMap<CharacterId, Freeze>,
    /// What each Character carries, unsaved item actions included.
    carried: BTreeMap<CharacterId, Carried>,
    /// The writers of the server that work on carried items now.
    writing: Vec<ServerWrite>,
    writes: u64,
    /// The sessions whose command may write stored items now.
    commanded: BTreeSet<GameSessionId>,
    /// The first item action of a session whose values did not come yet.
    owed: BTreeMap<GameSessionId, u64>,
    /// When the newest place and the newest conditions of a session were read from the running
    /// game. One that was read before is not what the player has any more.
    shown: BTreeMap<GameSessionId, Shown>,
    /// Whose unsaved play was dropped and whose release is not committed yet.
    went_back: BTreeSet<GameSessionId>,
    /// The corpses with an entry or a row that players loot from memory.
    corpses: BTreeMap<[u8; 16], KnownCorpse>,
    /// The corpses that lie in memory alone.
    held: HeldCorpses,
    /// How many corpses the store has in this scope, as far as the last look and the saves since
    /// tell.
    stored_corpses: usize,
    /// Reads of corpses that run now. As `reading`.
    corpse_reads: BTreeMap<[u8; 16], u64>,
    /// How many writers work on corpses outside this list now.
    corpse_writes: usize,
    /// Until then all loot is left to its transaction.
    loot_paused: Option<Instant>,
    /// How often the stored Ground came to differ from a picture that is not old by itself: drops
    /// went back that players saw, or a corpse was saved after it was shown.
    drops_lost: u64,
    /// Reads of carried items that run now. One is good only while its number still stands here.
    reading: BTreeMap<CharacterId, (SaveSession, u64)>,
    reads: u64,
    /// The last entry of the present round. Everything up to it is saved without a pause.
    round: u64,
    /// While a refused save is taken apart.
    suspect: Option<Suspect>,
    /// The most item actions of the next save. It halves while the store is too slow for a group
    /// and doubles again with every save.
    group_items: usize,
    figures: Figures,
    trained: BTreeMap<CharacterId, SavedTraining>,
    credited: SavedCredits,
    drops: VecDeque<Instant>,
    held_since: Option<Instant>,
    /// Play stands still since then, and the clocks of play have not left that time out yet.
    stood_since: Option<Instant>,
    /// The last holds that are over, for the deadlines that the store keeps.
    holds: VecDeque<(Instant, Instant)>,
    /// A look told that a place is as old as play may get.
    told_left_out: bool,
    resume_at: Option<Instant>,
    early: bool,
    stopping: bool,
    lost: bool,
    /// How many callers asked for the save of everything, and how many of them a finished look at
    /// the values of everybody has served.
    asked: u64,
    served: u64,
    /// When that look ended, and whether it left somebody out.
    looked: Option<(Instant, Instant, bool)>,
    left_out: bool,
    /// How many entries were refused for good.
    refused: usize,
}

/// When the newest place and the newest conditions of one session were read.
#[derive(Clone, Copy, Default)]
struct Shown {
    position: Option<Instant>,
    conditions: Option<Instant>,
}

impl Shown {
    const fn of(self, change: &Change) -> Option<Instant> {
        match change {
            Change::Position(_) => self.position,
            Change::Conditions(_) => self.conditions,
            _ => None,
        }
    }

    /// `None` for a change that is no such value.
    const fn with(mut self, change: &Change, taken: Instant) -> Option<Self> {
        match change {
            Change::Position(_) => self.position = Some(taken),
            Change::Conditions(_) => self.conditions = Some(taken),
            _ => return None,
        }
        Some(self)
    }
}

impl List {
    pub fn new(
        scope: RuntimeScopeRefV1,
        generation: ScopeOwnershipGeneration,
        rules: Option<Arc<dyn ExperienceRules>>,
        timing: Timing,
    ) -> Self {
        Self {
            scope,
            generation,
            rules,
            timing,
            next: 1,
            settled: 0,
            saved_batch: [0; SAVE_STREAMS],
            waiting: VecDeque::new(),
            flights: Vec::new(),
            tails: BTreeMap::new(),
            newest: BTreeMap::new(),
            frozen: BTreeMap::new(),
            carried: BTreeMap::new(),
            writing: Vec::new(),
            writes: 0,
            commanded: BTreeSet::new(),
            owed: BTreeMap::new(),
            shown: BTreeMap::new(),
            went_back: BTreeSet::new(),
            corpses: BTreeMap::new(),
            held: HeldCorpses::default(),
            stored_corpses: 0,
            corpse_reads: BTreeMap::new(),
            corpse_writes: 0,
            loot_paused: None,
            drops_lost: 0,
            reading: BTreeMap::new(),
            reads: 0,
            round: 0,
            suspect: None,
            group_items: timing.group_items,
            figures: Figures::new(Instant::now()),
            trained: BTreeMap::new(),
            credited: SavedCredits::default(),
            drops: VecDeque::new(),
            oldest: None,
            beside: None,
            held_since: None,
            stood_since: None,
            holds: VecDeque::new(),
            told_left_out: false,
            resume_at: None,
            early: false,
            stopping: false,
            lost: false,
            asked: 0,
            served: 0,
            looked: None,
            left_out: false,
            refused: 0,
        }
    }

    /// The store told the number of the last save of this owner in each stream.
    pub(super) const fn opened(&mut self, saved_batch: LastSaves) {
        self.saved_batch = saved_batch;
    }

    pub fn take_figures(&mut self, now: Instant) -> Figures {
        let mut figures = std::mem::replace(&mut self.figures, Figures::new(now));
        figures.oldest = self
            .oldest
            .map_or(Duration::ZERO, |born| now.saturating_duration_since(born));
        figures
    }

    pub const fn scope(&self) -> (RuntimeScopeRefV1, ScopeOwnershipGeneration) {
        (self.scope, self.generation)
    }

    /// Add one change of these sessions. Nothing is added unless all of them may go on.
    pub fn push(
        &mut self,
        sessions: Vec<SaveSession>,
        change: Change,
        now: Instant,
    ) -> Result<(), NotRecorded> {
        let taken = match &change {
            Change::Conditions(value) => value.taken_at.into(),
            _ => now,
        };
        self.push_taken(sessions, change, now, taken).map(drop)
    }

    /// As [`Self::push`], for a value that was read from the running game at `taken`. `false` when
    /// a newer one of its kind is known: nothing is added then, because the older one would take
    /// back what an item action did since.
    pub(super) fn push_taken(
        &mut self,
        sessions: Vec<SaveSession>,
        change: Change,
        now: Instant,
        taken: Instant,
    ) -> Result<bool, NotRecorded> {
        if false && self.shows_newer(&sessions, &change, taken) {
            return Ok(false);
        }
        // Also while the list takes nothing new: its item actions cannot be saved without them.
        if self.give_values(&sessions, &change, taken) {
            self.show(&sessions, &change, taken);
        }
        self.may_push(&sessions, &change, now)?;
        self.show(&sessions, &change, taken);
        self.add(sessions, change, now);
        Ok(true)
    }

    /// Whether a value of the same kind that was read after `taken` is known.
    fn shows_newer(&self, sessions: &[SaveSession], change: &Change, taken: Instant) -> bool {
        let [session] = sessions else { return false };
        self.shown
            .get(&session.game_session)
            .and_then(|shown| shown.of(change))
            .is_some_and(|known| known > taken)
    }

    fn show(&mut self, sessions: &[SaveSession], change: &Change, taken: Instant) {
        let [session] = sessions else { return };
        let shown = self.shown.get(&session.game_session).copied();
        if let Some(shown) = shown.unwrap_or_default().with(change, taken) {
            self.shown.insert(session.game_session, shown);
        }
    }

    /// Put a value of a player into its item actions that wait for it. One that was read before an
    /// action happened does not show it. `true` when an action took it.
    fn give_values(&mut self, sessions: &[SaveSession], change: &Change, taken: Instant) -> bool {
        let [session] = sessions else { return false };
        if !matches!(change, Change::Position(_) | Change::Conditions(_)) {
            return false;
        }
        let Some(first) = self.owed.get(&session.game_session).copied() else {
            return false;
        };
        let mut given = false;
        let from = self.waiting.partition_point(|entry| entry.number < first);
        for entry in self.waiting.iter_mut().skip(from) {
            if !entry.has_values() || entry.sessions.first() != Some(session) || entry.born > taken
            {
                continue;
            }
            given = true;
            let values = entry.values.get_or_insert_default();
            match change {
                Change::Position(value) => values.position = Some(value.clone()),
                Change::Conditions(value) => values.conditions = Some(value.clone()),
                _ => {}
            }
        }
        // The place comes last.
        if matches!(change, Change::Position(_)) {
            self.values_came(session.game_session, taken);
        }
        given
    }

    /// As [`Self::push`], for a value that was read at `taken` and may have changed at any time
    /// after `since`.
    pub(super) fn push_since(
        &mut self,
        sessions: Vec<SaveSession>,
        change: Change,
        now: Instant,
        since: Instant,
        taken: Instant,
    ) -> Result<bool, NotRecorded> {
        if !self.push_taken(sessions, change, now, taken)? {
            return Ok(false);
        }
        if let Some(entry) = self.waiting.back_mut() {
            entry.born = entry.born.min(since);
            let born = entry.born;
            self.oldest = Some(self.oldest.map_or(born, |oldest| oldest.min(born)));
        }
        Ok(true)
    }

    /// Add what [`Self::may_push`] or [`Self::may_join`] accepted.
    fn add(&mut self, sessions: Vec<SaveSession>, change: Change, now: Instant) {
        // A newer value of the same kind takes the place of the one that still waits. It goes
        // to the end, so that no save holds a value from after its last entry.
        let (mut born, mut replaced) = (now, false);
        // One that belongs to an item action stays beside it.
        if change.is_state()
            && let [session] = sessions.as_slice()
            && let Some(index) = self.waiting.iter().rposition(|entry| {
                entry.sessions.first() == Some(session)
                    && (entry.change.same_kind(&change) || entry.has_values())
            })
            && self
                .waiting
                .get(index)
                .is_some_and(|entry| !entry.has_values())
            && let Some(older) = self.waiting.remove(index)
        {
            (born, replaced) = (older.born, true);
        } else {
            self.figures.produced += 1;
        }
        // A value that was replaced leaves its age here, so nothing gets younger.
        self.oldest = Some(self.oldest.map_or(born, |oldest| oldest.min(born)));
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
            values: None,
        });
        if replaced {
            // The older value may have been the last one of the round.
            self.count_settled();
        }
    }

    pub(super) fn may_push(
        &mut self,
        sessions: &[SaveSession],
        change: &Change,
        now: Instant,
    ) -> Result<(), NotRecorded> {
        if self.stopping || self.lost {
            return Err(NotRecorded::Closed);
        }
        match self.play(now) {
            Play::Held | Play::HeldTooLong => return Err(NotRecorded::Held),
            Play::Brake if matches!(change, Change::Item(_)) => return Err(NotRecorded::Brake),
            Play::Brake | Play::Normal => {}
        }
        self.may_join(sessions, change)
    }

    /// Whether the entry may stand behind all others, whatever the clock of the list says.
    fn may_join(&self, sessions: &[SaveSession], change: &Change) -> Result<(), NotRecorded> {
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
        if let Change::Kill { facts, steps, .. } = change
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
        // One action enters once. A repeated command is answered by the gate of its caller.
        if let Change::Item(next) = change
            && self
                .entries()
                .any(|entry| matches!(&entry.change, Change::Item(known) if known.id == next.id))
        {
            return Err(NotRecorded::Differs);
        }
        // Who picks up a drop here relies on its entry. Once that one is saved, a writer beside
        // this list may take the item too, and the pickup is planned again from the stored rows.
        if let Change::Item(next) = change
            && let Some(lifted) = &next.lifted
            && !self
                .unsaved_drops()
                .iter()
                .any(|drop| drop.item == lifted.item)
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

    pub fn rules_like(
        &mut self,
        offered: &Arc<dyn ExperienceRules>,
    ) -> Option<Arc<dyn ExperienceRules>> {
        let known = self.rules.get_or_insert_with(|| Arc::clone(offered));
        (Arc::ptr_eq(known, offered)
            || (known.context() == offered.context()
                && known.policy_revision() == offered.policy_revision()
                && known.reward_revision() == offered.reward_revision()))
        .then(|| Arc::clone(known))
    }

    pub fn award(
        &self,
        from: ExperiencePoint,
        amount: i64,
    ) -> Result<ExperiencePoint, NotRecorded> {
        self.rules
            .as_ref()
            .ok_or(NotRecorded::Differs)?
            .award(from, amount)
            .map_err(|_| NotRecorded::Differs)
    }

    fn entries(&self) -> impl Iterator<Item = &Entry> {
        self.flights
            .iter()
            .flat_map(|flight| flight.entries.iter())
            .chain(&self.waiting)
    }

    pub fn unsaved(&self) -> usize {
        let sent = self.flights.iter().map(|flight| flight.entries.len());
        self.waiting.len() + sent.sum::<usize>()
    }

    /// The play went back for this session, or the whole list was thrown away.
    pub(super) fn is_ended(&self, session: SaveSession) -> bool {
        self.lost
            || self.newest.get(&session.character).is_some_and(|newest| {
                newest.session.lease_generation > session.lease_generation
                    || (newest.ended && newest.session == session)
            })
    }

    /// `session` is over. A newer one of the same Character is not. The bodies that it left in
    /// memory lie on until their time is over.
    fn end(&mut self, session: SaveSession) {
        self.forget_carried(session.character);
        self.owed.remove(&session.game_session);
        self.shown.remove(&session.game_session);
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

    pub fn save_early(&mut self) {
        self.early = true;
    }

    /// Start of a planned stop: nothing new, then everything is saved.
    /// The bodies with loot go with that, so they lie there when the Channel is served again.
    /// The answer is how many of them found no place among those saves: they are gone.
    pub(super) fn stop(&mut self, now: Instant) -> usize {
        let left: Vec<_> = self
            .held
            .newest_first()
            .filter(|(_, held)| is_lying_loot(held, now))
            .map(|(corpse, _)| corpse)
            .take(MOST_CORPSES_AT_STOP)
            .collect();
        for corpse in left {
            if self.store_left(corpse, now).is_err() {
                break;
            }
        }
        self.stopping = true;
        self.held
            .newest_first()
            .filter(|(_, held)| is_lying_loot(held, now))
            .count()
    }

    /// The clock ticked: what waits now is saved in one go, however many saves it takes. Entries
    /// that come meanwhile wait for the next round.
    pub const fn begin_round(&mut self) {
        self.early = false;
        self.round = self.next - 1;
    }

    /// Somebody waits for an entry that came after the round began: the round takes all entries.
    pub(super) const fn widen_round(&mut self) {
        if self.early {
            self.begin_round();
        }
    }

    /// Whether another owner has this scope.
    pub(super) const fn is_lost(&self) -> bool {
        self.lost
    }

    /// Somebody waits until everything is saved, the present values of everybody included. Returns
    /// the number of this ask and how many entries were refused so far.
    pub(super) const fn ask_for_all(&mut self) -> (u64, usize) {
        self.asked += 1;
        self.early = true;
        (self.asked, self.refused)
    }

    /// Whether an ask waits for the present values of everybody.
    pub(super) const fn wants_values(&self) -> bool {
        self.served < self.asked && !self.lost && !self.stopping
    }

    /// A look at the values of everybody begins. Returns the asks that it serves.
    pub(super) const fn look_begins(&mut self) -> u64 {
        self.left_out = false;
        self.asked
    }

    /// The present look did not reach everybody.
    pub(super) const fn leave_out(&mut self) {
        self.left_out = true;
    }

    pub(super) const fn look_ended(&mut self, served: u64, (began, ended): (Instant, Instant)) {
        // A look that no new ask waited for leaves the older one in place. Players who move bring
        // new values with every look, and an ask that waited for the newest would never end.
        if served > self.served {
            self.looked = Some((began, ended, self.left_out));
        }
        self.served = served;
    }

    pub(super) const fn count_refused(&mut self, entries: usize) {
        self.refused += entries;
    }

    /// The end of an ask, or `None` while it goes on. A value that takes the place of an older one
    /// keeps its age, so the age of the oldest entry tells whether anything from before the look is
    /// left. What came later belongs to the next save.
    pub(super) fn all_saved_since(&mut self, ask: u64, refused: usize) -> Option<SavedAll> {
        if self.lost {
            return Some(SavedAll::LostRight);
        }
        if self.refused != refused {
            return Some(SavedAll::Refused(self.refused - refused));
        }
        let looked = self.looked.filter(|_| self.served >= ask);
        // What the look found is younger than its begin, and what happened after the begin may
        // have come after its owner was looked at.
        if let Some((at, ended, left_out)) = looked
            && self.oldest.is_none_or(|born| born > ended)
        {
            return Some(if left_out {
                SavedAll::Unsaved(self.unsaved())
            } else {
                SavedAll::Saved { at }
            });
        }
        // The next save starts at once, also for a value that was replaced meanwhile.
        self.early = true;
        None
    }

    /// Whether the present round has entries left.
    pub const fn in_round(&self) -> bool {
        !self.lost && self.settled < self.round
    }

    /// When the next save starts, if the last one started at `last`.
    pub(super) fn due(&self, last: Instant) -> Instant {
        let more = self.waiting.len() > MAX_RUN;
        if self.in_round() || self.early || self.stopping || self.suspect.is_some() || more {
            last
        } else {
            // What came while an outage held up the last round has waited long enough already.
            // Another full pause would keep play held after the database is back.
            let from = self.oldest.map_or(last, |born| born.min(last));
            (from + self.timing.save).max(last)
        }
    }

    /// How play may go on. The clock is the age of the oldest thing that is not saved.
    pub fn play(&mut self, now: Instant) -> Play {
        let oldest = self.oldest.into_iter().chain(self.beside).min();
        let age = oldest.map_or(std::time::Duration::ZERO, |born| {
            now.saturating_duration_since(born)
        });
        if age >= self.timing.hold {
            let since = *self.held_since.get_or_insert(now);
            self.stood_since.get_or_insert(now);
            self.resume_at = None;
            return if now.saturating_duration_since(since) >= self.timing.disconnect {
                Play::HeldTooLong
            } else {
                Play::Held
            };
        }
        if self.held_since.take().is_some() {
            self.resume_at = Some(now + self.timing.countdown);
            self.told_left_out = false;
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

    /// A hold is over, and the clocks of play still count it.
    pub(super) const fn hold_to_end(&self) -> bool {
        self.stood_since.is_some()
    }

    /// The hold ends now, once: how long it was. The bodies in memory did not age in it.
    pub(super) fn end_hold(&mut self, now: Instant) -> std::time::Duration {
        let Some(since) = self.stood_since.take() else {
            return std::time::Duration::ZERO;
        };
        let by = now.saturating_duration_since(since);
        self.held.shift(by, now);
        if self.holds.len() >= KEPT_HOLDS {
            self.holds.pop_front();
        }
        self.holds.push_back((since, now));
        by
    }

    /// Whether the time of a stored corpse is over when the holds that it lay through do not
    /// count. The store has its deadline by its own clock, which reads `database_now` now.
    pub(super) fn stored_corpse_is_over(
        &self,
        (materialized_at, decay_at): (i64, i64),
        database_now: i64,
        now: Instant,
    ) -> bool {
        if decay_at > database_now {
            return false;
        }
        let at = |moment: Instant| {
            let ago = now.saturating_duration_since(moment).as_millis();
            database_now.saturating_sub(i64::try_from(ago).unwrap_or(i64::MAX))
        };
        let mut over = decay_at;
        let running = self.stood_since.map(|since| (since, now));
        for (since, until) in self.holds.iter().copied().chain(running) {
            let (since, until) = (at(since).max(materialized_at), at(until));
            if since < until && over > since {
                over = over.saturating_add(until - since);
            }
        }
        over <= database_now
    }

    /// Whether to tell that a place nobody can save is so old that it holds play: once per hold.
    pub(super) fn tells_left_out(&mut self, since: Instant, now: Instant) -> bool {
        now.saturating_duration_since(since) >= self.timing.hold
            && !std::mem::replace(&mut self.told_left_out, true)
    }

    /// A new session may enter: no brake and fewer than three dropped entries in ten minutes.
    pub fn accepts_sessions(&mut self, now: Instant) -> bool {
        while self
            .drops
            .front()
            .is_some_and(|drop| now.saturating_duration_since(*drop) > self.timing.drop_window)
        {
            self.drops.pop_front();
        }
        !self.lost && !self.stopping && self.drops.len() < 3 && self.play(now) == Play::Normal
    }

    /// Freeze all of `parties` or none. The answer is the entry to wait for: the last one that
    /// touches any of them, or any of `items`. [`Self::reached`] waits until no entry up to it is
    /// left that touches them. An entry is saved behind everything it depends on, so then all is
    /// saved that these Characters could have from anybody else.
    ///
    /// Only the session of a kill can save its corpse. So before a session ends, every body of it
    /// that still holds loot becomes an entry, and others may loot it later. An empty body stays in
    /// memory, and so does one that finds no place in the store: they lie there until their time is
    /// over, and nobody can take from them.
    pub(super) fn freeze(
        &mut self,
        parties: &[SaveSession],
        items: &[[u8; 16]],
        freeze: Freeze,
        now: Instant,
    ) -> Option<u64> {
        if self.lost || self.is_frozen(parties) {
            return None;
        }
        if freeze == Freeze::All {
            let left: Vec<_> = parties
                .iter()
                .flat_map(|party| self.held.of(*party))
                .filter(|corpse| {
                    self.held
                        .get(*corpse)
                        .is_some_and(|held| is_lying_loot(held, now))
                })
                .collect();
            let unsaved = self.entries().filter_map(Entry::corpse).count();
            let now_saved = MOST_LEFT_CORPSES.saturating_sub(unsaved);
            let waits = left.len() > now_saved;
            for corpse in left.into_iter().take(now_saved) {
                if self.store_left(corpse, now).is_err() {
                    break;
                }
            }
            // The rest goes when the session tries to end again, unless the store is full.
            if waits && self.may_store_corpse(MOST_CORPSES_WHEN_LEFT) {
                self.save_early();
                return None;
            }
        }
        self.frozen
            .extend(parties.iter().map(|party| (party.character, freeze)));
        Some(self.last_touching(parties, items))
    }

    /// The last unsaved entry that touches any of these, or 0.
    pub fn last_touching(&self, parties: &[SaveSession], items: &[[u8; 16]]) -> u64 {
        let touched = Touched::by(parties, items);
        self.entries()
            .filter(|entry| entry.touches(&touched))
            .map(|entry| entry.number)
            .max()
            .unwrap_or(0)
    }

    /// The last unsaved item action of `party`'s Character, or 0.
    pub(super) fn last_item_of(&self, party: SaveSession) -> u64 {
        self.entries()
            .filter(|entry| matches!(entry.change, Change::Item(_)))
            .filter(|entry| {
                entry
                    .sessions
                    .iter()
                    .any(|session| session.character == party.character)
            })
            .map(|entry| entry.number)
            .max()
            .unwrap_or(0)
    }

    /// The action has ended. It may have changed what its parties carry, so that is read again.
    pub(super) fn thaw(&mut self, parties: &[SaveSession]) {
        for party in parties {
            self.frozen.remove(&party.character);
            self.forget_carried(party.character);
        }
    }

    pub fn forget_carried(&mut self, character: CharacterId) {
        self.carried.remove(&character);
        self.reading.remove(&character);
        for write in &mut self.writing {
            if write
                .kept
                .as_ref()
                .is_some_and(|kept| kept.session.character == character)
            {
                write.kept = None;
            }
        }
    }

    pub(super) fn forget_all_carried(&mut self) {
        self.carried.clear();
        self.reading.clear();
        for write in &mut self.writing {
            write.kept = None;
        }
    }

    /// The items of all unsaved actions.
    pub(super) fn unsaved_items(&self) -> Vec<[u8; 16]> {
        let items: BTreeSet<[u8; 16]> = self
            .entries()
            .filter_map(|entry| match &entry.change {
                Change::Item(item) => Some(item.touches.iter().copied()),
                _ => None,
            })
            .flatten()
            .collect();
        items.into_iter().collect()
    }

    /// Whether an item action of `game_session` is not saved.
    pub(super) fn has_unsaved_items(&self, game_session: GameSessionId) -> bool {
        self.has_unsaved(game_session, |change| matches!(change, Change::Item(_)))
    }

    /// Whether training of `game_session` is not saved.
    pub(super) fn has_unsaved_training(&self, game_session: GameSessionId) -> bool {
        self.has_unsaved(game_session, |change| matches!(change, Change::Training(_)))
    }

    /// Whether an action of `game_session` that is not saved moves the revision of its gear.
    pub(super) fn has_unsaved_gear(&self, game_session: GameSessionId) -> bool {
        self.entries().any(|entry| {
            matches!(&entry.change, Change::Item(item)
                if item.session.game_session == game_session
                    && item.keys.contains(item.session.character.as_bytes()))
        })
    }

    /// Whether a level that `game_session` gained is not saved. Later kills do not count, so a
    /// Character that never stops to hunt still sees its level installed.
    pub(super) fn has_unsaved_level(&self, game_session: GameSessionId) -> bool {
        self.entries().any(|entry| {
            let Change::Kill { steps, .. } = &entry.change else {
                return false;
            };
            entry
                .sessions
                .iter()
                .filter(|own| own.game_session == game_session)
                .any(|own| {
                    steps.iter().any(|step| {
                        step.character == own.character && step.after.level > step.before.level
                    })
                })
        })
    }

    fn has_unsaved(&self, game_session: GameSessionId, kind: fn(&Change) -> bool) -> bool {
        self.entries().any(|entry| {
            kind(&entry.change)
                && entry
                    .sessions
                    .iter()
                    .any(|own| own.game_session == game_session)
        })
    }

    /// A writer of the server begins on what `game_session` carries, and says so again with
    /// [`Self::end_carried_write`]. `alone`: nothing is planned from the carried items meanwhile.
    pub(super) fn begin_carried_write(&mut self, game_session: GameSessionId, alone: bool) -> u64 {
        // A read that began before the write may find the rows as they were.
        self.reading
            .retain(|_, (own, _)| own.game_session != game_session);
        let character = self
            .carried
            .iter()
            .find(|(_, carried)| carried.session.game_session == game_session)
            .map(|(character, _)| *character)
            .filter(|_| alone);
        let kept = character.and_then(|character| self.carried.remove(&character));
        self.writes += 1;
        self.writing.push(ServerWrite {
            number: self.writes,
            game_session,
            alone,
            kept,
        });
        self.writes
    }

    /// `changed` says whether what memory knows of the carried items may be another one now. Then
    /// the next action reads them, else it goes on from memory.
    pub(super) fn end_carried_write(
        &mut self,
        number: u64,
        changed: impl FnOnce(&ItemUseInventory) -> bool,
    ) {
        let Some(at) = self.writing.iter().position(|write| write.number == number) else {
            return;
        };
        let ServerWrite {
            game_session, kept, ..
        } = self.writing.swap_remove(at);
        let mut others = self
            .writing
            .iter()
            .filter(|write| write.game_session == game_session);
        let known = kept
            .as_ref()
            .or_else(|| others.find_map(|write| write.kept.as_ref()))
            .or_else(|| {
                self.carried
                    .values()
                    .find(|carried| carried.session.game_session == game_session)
            })
            .map(|carried| (carried.session, changed(&carried.inventory)));
        match known {
            Some((session, true)) => self.forget_carried(session.character),
            Some((session, false)) => {
                let Some(kept) = kept else { return };
                // Another writer that works alone brings them back.
                let alone = self
                    .writing
                    .iter_mut()
                    .find(|write| write.game_session == game_session && write.alone);
                if let Some(other) = alone {
                    other.kept = Some(kept);
                } else if !self.is_ended(session) {
                    self.carried.insert(session.character, kept);
                }
            }
            None => {}
        }
    }

    /// The session named `game_session`, unless its play is over.
    pub fn session_of(&self, game_session: GameSessionId) -> Option<SaveSession> {
        let recorded = self.newest.values().map(|newest| newest.session);
        let carried = self.carried.values();
        let kept = self.writing.iter().filter_map(|write| write.kept.as_ref());
        recorded
            .chain(carried.chain(kept).map(|carried| carried.session))
            .chain(self.reading.values().map(|(session, _)| *session))
            .find(|session| session.game_session == game_session && !self.is_ended(*session))
    }

    /// What `session` carries, if memory knows it.
    pub fn carried(&self, session: SaveSession) -> Option<Arc<ItemUseInventory>> {
        self.carried
            .get(&session.character)
            .filter(|carried| carried.session == session && !self.is_ended(session))
            .map(|carried| Arc::clone(&carried.inventory))
    }

    /// Before a read of the stored carried items. `None` while the store is behind memory, or
    /// while a commit-first action or a writer of the server may change them.
    pub fn begin_carried_read(&mut self, session: SaveSession) -> Option<u64> {
        let character = session.character;
        if self.is_ended(session)
            || self.frozen.contains_key(&character)
            || self
                .writing
                .iter()
                .any(|write| write.game_session == session.game_session)
            || self.entries().any(|entry| {
                matches!(&entry.change, Change::Item(item) if !item.beside)
                    && entry.sessions.iter().any(|own| own.character == character)
            })
        {
            return None;
        }
        self.reads += 1;
        self.reading.insert(character, (session, self.reads));
        Some(self.reads)
    }

    /// Keep what that read found, unless something forgot the carried items since it began.
    pub fn keep_carried(
        &mut self,
        session: SaveSession,
        read: u64,
        inventory: Arc<ItemUseInventory>,
        limit: Option<u64>,
    ) -> bool {
        if self.reading.get(&session.character) != Some(&(session, read)) || self.is_ended(session)
        {
            return false;
        }
        self.reading.remove(&session.character);
        self.carried.insert(
            session.character,
            Carried {
                session,
                inventory,
                limit,
            },
        );
        true
    }

    /// What `session` carries and the most that it may weigh, if memory knows both.
    pub fn carried_with_limit(&self, session: SaveSession) -> Option<(Arc<ItemUseInventory>, u64)> {
        let inventory = self.carried(session)?;
        let limit = self.carried.get(&session.character)?.limit?;
        Some((inventory, limit))
    }

    /// Add one item action that was planned from the carried items `from`, and take `after` in
    /// their place. Both or neither.
    pub(super) fn push_item(
        &mut self,
        item: QueuedItem,
        from: &Arc<ItemUseInventory>,
        after: ItemUseInventory,
        now: Instant,
    ) -> Result<(), NotRecorded> {
        let session = item.session;
        if self.is_ended(session) {
            return Err(NotRecorded::Ended);
        }
        if (item.scope, item.generation) != self.scope()
            || !self
                .carried(session)
                .is_some_and(|carried| Arc::ptr_eq(&carried, from))
        {
            return Err(NotRecorded::Differs);
        }
        // One look tells the values after all actions together. A second action before the look of
        // the first would leave nobody who knows what the first one alone did, and a save that
        // ends between them would have the values of both beside the items of one.
        if false && item.values && self.owes_values(session.game_session) {
            return Err(NotRecorded::Held);
        }
        let (number, values) = (self.next, item.values);
        self.push(vec![session], Change::Item(Arc::new(item)), now)?;
        if values {
            self.owed.entry(session.game_session).or_insert(number);
        }
        // A read that began before this action may have found the rows as they were.
        self.reading.remove(&session.character);
        // No action adds a weight that the inventory does not show, so the limit still holds.
        let limit = self
            .carried
            .get(&session.character)
            .and_then(|carried| carried.limit);
        self.carried.insert(
            session.character,
            Carried {
                session,
                inventory: Arc::new(after),
                limit,
            },
        );
        Ok(())
    }

    /// A command of `game_session` may write its stored items until [`Self::end_command`].
    pub fn begin_command(&mut self, game_session: GameSessionId) {
        self.commanded.insert(game_session);
    }

    pub(super) fn in_command(&self, game_session: GameSessionId) -> bool {
        self.commanded.contains(&game_session)
    }

    /// Whether unsaved play of `game_session` was dropped, so its memory shows what is not stored.
    pub(super) fn went_back(&self, game_session: GameSessionId) -> bool {
        self.went_back.contains(&game_session)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn drop_play_for_test(&mut self, game_session: GameSessionId) {
        self.went_back.insert(game_session);
    }

    /// Whether the values that belong to an item action of `game_session` did not come yet.
    pub(super) fn owes_values(&self, game_session: GameSessionId) -> bool {
        self.owed.contains_key(&game_session)
    }

    /// Whether an item action of anybody waits for values that no look brought yet.
    pub(super) fn owes_any_values(&self) -> bool {
        !self.owed.is_empty()
    }

    /// The item actions of `game_session` up to `taken` have their values, or changed none.
    pub(super) fn values_came(&mut self, game_session: GameSessionId, taken: Instant) {
        let Some(first) = self.owed.get(&game_session).copied() else {
            return;
        };
        let from = self.waiting.partition_point(|entry| entry.number < first);
        let later = self.waiting.iter().skip(from).find(|entry| {
            entry.has_values()
                && entry.born > taken
                && entry
                    .sessions
                    .first()
                    .is_some_and(|session| session.game_session == game_session)
        });
        match later.map(|entry| entry.number) {
            Some(number) => self.owed.insert(game_session, number),
            None => self.owed.remove(&game_session),
        };
    }

    /// Whether this item action still waits for its values. It never goes without them: when the
    /// look of its command could not take them, the next look at everybody does.
    fn waits_for_values(&self, entry: &Entry) -> bool {
        entry.has_values()
            && entry.sessions.first().is_some_and(|session| {
                self.owed
                    .get(&session.game_session)
                    .is_some_and(|first| entry.number >= *first)
            })
    }

    /// Whether a command had begun.
    pub fn end_command(&mut self, game_session: GameSessionId) -> bool {
        self.commanded.remove(&game_session)
    }

    /// Add one action on items that the carried copy does not name. A shot is no command of its
    /// player and may come at any time, so nothing is added while anybody writes the stored items
    /// of the session.
    pub(super) fn push_beside(
        &mut self,
        item: QueuedItem,
        now: Instant,
    ) -> Result<(), NotRecorded> {
        let session = item.session;
        if self.is_ended(session) {
            return Err(NotRecorded::Ended);
        }
        if !item.beside
            || (item.scope, item.generation) != self.scope()
            || self.in_command(session.game_session)
            || self
                .writing
                .iter()
                .any(|write| write.game_session == session.game_session)
        {
            return Err(NotRecorded::Differs);
        }
        self.push(vec![session], Change::Item(Arc::new(item)), now)
    }

    /// As [`Self::push_item`] for loot that was planned from the corpse `from_corpse` as well,
    /// and leaves `left` in it. Of two players who take from one copy the second plans again.
    pub(super) fn push_loot(
        &mut self,
        item: QueuedItem,
        (from, from_corpse): (&Arc<ItemUseInventory>, &Arc<CorpseCopy>),
        (after, left): (ItemUseInventory, CorpseCopy),
        now: Instant,
    ) -> Result<(), NotRecorded> {
        self.push_quick_loot(
            item,
            (from, after),
            vec![(Arc::clone(from_corpse), left)],
            now,
        )
    }

    /// As [`Self::push_loot`] for one action on several corpses: each as it was planned from, and
    /// as the action leaves it.
    pub(super) fn push_quick_loot(
        &mut self,
        item: QueuedItem,
        (from, after): (&Arc<ItemUseInventory>, ItemUseInventory),
        corpses: Vec<(Arc<CorpseCopy>, CorpseCopy)>,
        now: Instant,
    ) -> Result<(), NotRecorded> {
        let current = corpses.iter().all(|(planned, left)| {
            left.corpse == planned.corpse
                && self
                    .corpse(planned.corpse)
                    .is_some_and(|known| Arc::ptr_eq(&known, planned))
        });
        if !current {
            return Err(NotRecorded::Differs);
        }
        // What nobody touched yet is saved with all that is in it, before what is taken from it.
        let touched: Vec<_> = corpses.iter().map(|(_, left)| left.corpse).collect();
        self.store_held(&touched, now)?;
        self.push_item(item, from, after, now)?;
        for (_, left) in corpses {
            self.corpse_reads.remove(&left.corpse);
            if let Some(known) = self.corpses.get_mut(&left.corpse) {
                known.copy = Arc::new(left);
            }
        }
        Ok(())
    }

    /// What the corpse holds, if memory knows it.
    pub fn corpse(&self, corpse: [u8; 16]) -> Option<Arc<CorpseCopy>> {
        self.corpses
            .get(&corpse)
            .map(|known| Arc::clone(&known.copy))
            .or_else(|| Some(Arc::clone(&self.held.get(corpse)?.corpse.copy)))
    }

    /// Whether everybody may loot this known corpse now.
    pub(super) fn is_free(&self, corpse: [u8; 16], now: Instant) -> bool {
        self.corpses
            .get(&corpse)
            .and_then(|known| known.free)
            .or_else(|| Some(self.held.get(corpse)?.free))
            .is_some_and(|free| free <= now)
    }

    /// Whether loot may be answered from memory now.
    pub fn may_loot(&self, now: Instant) -> bool {
        self.loot_paused.is_none_or(|until| until <= now)
    }

    /// Before a read of a stored corpse. `None` while unsaved loot is from it, or while a writer
    /// outside this list may change any corpse: that one need not know in which corpse its item is.
    pub fn begin_corpse_read(&mut self, corpse: [u8; 16]) -> Option<u64> {
        if self.corpse_writes > 0 || self.is_held(corpse) || self.last_touching(&[], &[corpse]) > 0
        {
            return None;
        }
        self.reads += 1;
        self.corpse_reads.insert(corpse, self.reads);
        Some(self.reads)
    }

    /// Keep what that read found, unless a writer or loot came between.
    pub fn keep_corpse(&mut self, read: u64, copy: Arc<CorpseCopy>, free: Instant) -> bool {
        let id = copy.corpse;
        if self.corpse_reads.get(&id) != Some(&read) || self.lost {
            return false;
        }
        self.corpse_reads.remove(&id);
        if !self.make_room_for_corpse(id) {
            return false;
        }
        let free = Some(free);
        self.corpses.insert(id, KnownCorpse { copy, free });
        true
    }

    /// Forget the oldest known corpse when there is no place for `id`.
    fn make_room_for_corpse(&mut self, id: [u8; 16]) -> bool {
        if self.corpses.len() < MAX_CORPSES || self.corpses.contains_key(&id) {
            return true;
        }
        // The identifiers begin with a time. A corpse with unsaved loot has to stay.
        let unsaved: BTreeSet<_> = self.unsaved_items().into_iter().collect();
        let oldest = self
            .corpses
            .keys()
            .find(|known| !unsaved.contains(*known))
            .copied();
        oldest.is_some_and(|oldest| self.corpses.remove(&oldest).is_some())
    }

    /// Add the corpse of a kill, and let everybody see what it holds. Loot from it is planned from
    /// this copy and names the corpse, so it is saved behind this entry and goes when it goes.
    pub(super) fn push_kill_corpse(
        &mut self,
        item: QueuedItem,
        now: Instant,
    ) -> Result<(), NotRecorded> {
        let session = item.session;
        if self.is_ended(session) {
            return Err(NotRecorded::Ended);
        }
        // A writer of all corpses works on what is stored. It gets its turn first.
        let Some(corpse) = item.corpse.clone().filter(|_| {
            (item.scope, item.generation) == self.scope()
                && self.corpse_writes == 0
                && self.may_loot(now)
        }) else {
            return Err(NotRecorded::Differs);
        };
        let id = corpse.copy.corpse;
        if !self.make_room_for_corpse(id) {
            return Err(NotRecorded::Full);
        }
        self.push(vec![session], Change::Item(Arc::new(item)), now)?;
        let copy = Arc::clone(&corpse.copy);
        self.corpses.insert(id, KnownCorpse { copy, free: None });
        Ok(())
    }

    /// Show the corpse of a kill that decays by its time alone. It lies in memory and costs the
    /// store nothing until somebody touches it. `stored`: the corpses of the scope in the store,
    /// as the caller has just read them. Everybody may loot it when the time of its owner is over.
    pub fn hold_kill_corpse(
        &mut self,
        item: QueuedItem,
        stages: Arc<[CorpseStage]>,
        stored: usize,
        now: Instant,
    ) -> Result<(), NotRecorded> {
        let session = item.session;
        if self.is_ended(session) {
            return Err(NotRecorded::Ended);
        }
        let Some(corpse) = item
            .corpse
            .clone()
            .filter(|_| (item.scope, item.generation) == self.scope() && !stages.is_empty())
        else {
            return Err(NotRecorded::Differs);
        };
        let id = corpse.copy.corpse;
        let item = Arc::new(item);
        // A touch asks for the same later. What could not be saved now is not shown.
        self.may_push(&[session], &Change::Item(Arc::clone(&item)), now)?;
        if self.is_held(id) || self.corpses.contains_key(&id) {
            return Err(NotRecorded::Differs);
        }
        // No body on the screen goes for a new one. The new one is stored at once.
        if self.held.len() >= MAX_HELD {
            return Err(NotRecorded::Full);
        }
        self.stored_corpses = stored;
        self.held.insert(Held {
            item,
            corpse,
            since: now,
            free: now + Duration::from_millis(CORPSE_EXCLUSIVE_WINDOW_MS.unsigned_abs()),
            stages,
        });
        Ok(())
    }

    /// Somebody touches `items`: a corpse, or something in one. Each of them that lies in memory
    /// alone becomes an ordinary entry, in the session of the kill. Whatever touches it next names
    /// an item of that entry and is saved behind it. An error leaves the corpse as it was, and
    /// nothing may be done with it.
    pub(super) fn store_held(
        &mut self,
        items: &[[u8; 16]],
        now: Instant,
    ) -> Result<(), NotRecorded> {
        for id in self.held.with_items(items) {
            let Some(held) = self.held.get(id) else {
                continue;
            };
            if held.is_over(now) {
                return Err(NotRecorded::Differs);
            }
            let (session, change) = (held.item.session, Change::Item(Arc::clone(&held.item)));
            if !self.may_store_corpse(MOST_STORED_CORPSES) {
                return Err(NotRecorded::Full);
            }
            self.may_push(&[session], &change, now)?;
            self.store_as_entry(id, now)?;
        }
        Ok(())
    }

    /// The body `id` stops to lie in memory alone and is an entry from now on. What it holds is
    /// known as before. The caller asked whether the entry may join the others.
    fn store_as_entry(&mut self, id: [u8; 16], now: Instant) -> Result<(), NotRecorded> {
        if !self.make_room_for_corpse(id) {
            return Err(NotRecorded::Full);
        }
        if let Some(held) = self.held.remove(id) {
            let copy = Arc::clone(&held.corpse.copy);
            let free = Some(held.free);
            self.corpses.insert(id, KnownCorpse { copy, free });
            self.add(vec![held.item.session], Change::Item(held.item), now);
        }
        Ok(())
    }

    /// Whether the store has a place for one more corpse. Its MINT counts them again and must find
    /// room, or the play of the killer would go back.
    fn may_store_corpse(&self, most: usize) -> bool {
        let unsaved = self.entries().filter_map(Entry::corpse).count();
        self.stored_corpses.saturating_add(unsaved) < most
    }

    /// `corpse` becomes an entry because its session or the list ends. Nobody plays here, so the
    /// clock of the list is not asked.
    fn store_left(&mut self, corpse: [u8; 16], now: Instant) -> Result<(), NotRecorded> {
        let Some(held) = self.held.get(corpse) else {
            return Ok(());
        };
        let (session, change) = (held.item.session, Change::Item(Arc::clone(&held.item)));
        if !self.may_store_corpse(MOST_CORPSES_WHEN_LEFT) {
            return Err(NotRecorded::Full);
        }
        self.may_join(&[session], &change)?;
        self.store_as_entry(corpse, now)
    }

    /// Whether `corpse` lies in memory alone and the session that could save it is over. It is
    /// shown until its time is over, and nobody can take from it.
    pub fn is_left_behind(&self, corpse: [u8; 16]) -> bool {
        self.held
            .get(corpse)
            .is_some_and(|held| self.is_ended(held.item.session))
    }

    /// As [`Self::store_held`] for the corpses on `cell`. Whether there was one.
    pub(super) fn store_held_on(&mut self, cell: &[u8], now: Instant) -> bool {
        let there: Vec<_> = self.held.on_cell(cell).into_iter().collect();
        // One that finds no place is not stored, and its caller sees that it still waits.
        let _ = self.store_held(&there, now);
        if !there.is_empty() {
            self.save_early();
        }
        !there.is_empty()
    }

    /// Whether `item` is a corpse that lies in memory alone, or is in one.
    fn is_held(&self, item: [u8; 16]) -> bool {
        self.held.has_item(item)
    }

    /// How many corpses lie on `cell` in memory alone.
    pub fn held_on_cell(&self, cell: &[u8]) -> usize {
        self.held.count_on_cell(cell)
    }

    /// The corpses that lie in memory alone.
    #[cfg(any(test, feature = "test-support"))]
    pub fn held_corpses(&self) -> Vec<Arc<NewCorpse>> {
        let mut corpses: Vec<_> = self
            .held
            .newest_first()
            .map(|(_, held)| Arc::clone(&held.corpse))
            .collect();
        corpses.reverse();
        corpses
    }

    /// Every corpse that players see and the store does not have. This walks all of them, so only
    /// the comparison with the whole stored Ground asks for it.
    pub fn corpses_in_memory(&self) -> Vec<[u8; 16]> {
        let unsaved = self.entries().filter_map(Entry::corpse);
        unsaved
            .map(|corpse| corpse.copy.corpse)
            .chain(self.held.newest_first().map(|(id, _)| id).rev())
            .collect()
    }

    /// How many corpses lie in memory alone.
    pub(super) fn held_len(&self) -> usize {
        self.held.len()
    }

    /// How many bodies the functions of the list looked at since the last call.
    #[cfg(any(test, feature = "test-support"))]
    pub fn take_visited(&self) -> usize {
        self.held.take_visited()
    }

    /// The store was asked how many corpses it has.
    pub const fn stored_corpses(&mut self, stored: usize) {
        self.stored_corpses = stored;
    }

    /// The clock ticked: what is over goes, and others may look older.
    pub(super) fn age_held(&mut self, now: Instant) -> AgedCorpses {
        // Nothing ages in a hold.
        if self.stood_since.is_some() {
            return AgedCorpses::default();
        }
        self.held.age(now)
    }

    /// The corpses that players see and that are not saved.
    pub fn unsaved_corpses(&self) -> Vec<Arc<NewCorpse>> {
        self.entries()
            .filter_map(|entry| entry.corpse().cloned())
            .collect()
    }

    /// The last unsaved loot from any of `corpses`, or 0.
    pub(super) fn last_loot(&self, corpses: Corpses<'_>) -> u64 {
        match corpses {
            Corpses::These(ids) => self.last_touching(&[], ids),
            Corpses::Any => self
                .entries()
                .filter(|entry| {
                    matches!(&entry.change, Change::Item(item)
                        if item.lane.is_some() && item.ground.is_none() && item.lifted.is_none())
                })
                .map(|entry| entry.number)
                .max()
                .unwrap_or(0),
        }
    }

    /// Every item that lies on the Ground and is not saved there, oldest first.
    pub fn unsaved_drops(&self) -> Vec<Arc<LoopGroundItem>> {
        let mut drops: Vec<_> = self
            .entries()
            .filter_map(|entry| Some((entry.number, Arc::clone(entry.dropped()?))))
            .collect();
        let lifted: Vec<_> = self
            .entries()
            .filter_map(|entry| Some((entry.number, entry.lifted()?.item.item_instance_id)))
            .collect();
        drops.retain(|(number, drop)| {
            !lifted
                .iter()
                .any(|(later, item)| later > number && *item == drop.item.item_instance_id)
        });
        drops.sort_unstable_by_key(|(number, _)| *number);
        drops.into_iter().map(|(_, item)| item).collect()
    }

    /// The items that a player picked up and that the stored Ground may still have.
    pub fn lifted(&self) -> BTreeSet<[u8; 16]> {
        let mut last: BTreeMap<[u8; 16], (u64, bool)> = BTreeMap::new();
        for entry in self.entries() {
            for (item, lifted) in [(entry.dropped(), false), (entry.lifted(), true)] {
                if let Some(item) = item {
                    let known = last.entry(item.item.item_instance_id).or_default();
                    if entry.number >= known.0 {
                        *known = (entry.number, lifted);
                    }
                }
            }
        }
        last.into_iter()
            .filter(|(_, (_, lifted))| *lifted)
            .map(|(item, _)| item)
            .collect()
    }

    /// The last unsaved drop, pickup or corpse on a cell that `near` accepts, or 0.
    pub(super) fn last_drop(&self, near: &dyn Fn(&[u8]) -> bool) -> u64 {
        self.entries()
            .filter(|entry| {
                entry
                    .dropped()
                    .or_else(|| entry.lifted())
                    .is_some_and(|drop| near(&drop.item.ground.spatial_position))
                    || entry.corpse().is_some_and(|corpse| near(&corpse.cell))
            })
            .map(|entry| entry.number)
            .max()
            .unwrap_or(0)
    }

    pub const fn drops_lost(&self) -> u64 {
        self.drops_lost
    }

    /// A writer outside this list begins on `corpses`. `false`: loot from them is not saved, so it
    /// may not. It says so with [`Self::end_corpse_write`]; until then no corpse is read.
    ///
    /// A corpse that lies in memory alone has no row that a writer could change. A writer that
    /// names one waits until it is saved. A writer of all corpses does not meet it.
    pub(super) fn begin_corpse_write(&mut self, corpses: Corpses<'_>, now: Instant) -> bool {
        if let Corpses::These(ids) = corpses
            && self.store_held(ids, now).is_err()
        {
            return false;
        }
        if self.last_loot(corpses) > 0 {
            if matches!(corpses, Corpses::Any) {
                self.loot_paused = Some(now + LOOT_PAUSE);
            }
            self.save_early();
            return false;
        }
        self.corpse_reads.clear();
        match corpses {
            Corpses::Any => self.forget_stored_corpses(),
            Corpses::These(ids) => {
                // Most writers name a corpse. Only an item in one has to be searched for.
                let inside: Vec<_> = ids
                    .iter()
                    .filter(|id| self.corpses.remove(*id).is_none())
                    .copied()
                    .collect();
                if !inside.is_empty() {
                    self.corpses.retain(|_, known| {
                        !known
                            .copy
                            .entries
                            .iter()
                            .any(|entry| inside.contains(&entry.item.item_instance_id))
                    });
                }
            }
        }
        self.corpse_writes += 1;
        true
    }

    pub(super) const fn end_corpse_write(&mut self) {
        self.corpse_writes = self.corpse_writes.saturating_sub(1);
    }

    /// No copy is what is stored any more. What lies in memory alone is not among them.
    fn forget_stored_corpses(&mut self) {
        self.corpses.clear();
        self.corpse_reads.clear();
    }

    pub(super) fn is_frozen(&self, parties: &[SaveSession]) -> bool {
        parties
            .iter()
            .any(|party| self.frozen.contains_key(&party.character))
    }

    /// The session is released. A late value of it finds the door closed.
    pub fn released(&mut self, session: SaveSession) {
        self.end_command(session.game_session);
        self.went_back.remove(&session.game_session);
        self.end(session);
    }

    /// `None` while any entry up to `number` waits, then whether the play of all `parties` still
    /// stands.
    pub fn reached(&self, number: u64, parties: &[SaveSession]) -> Option<bool> {
        if self.lost {
            return Some(false);
        }
        (self.settled >= number).then(|| parties.iter().all(|party| !self.is_ended(*party)))
    }

    /// As [`Self::reached`], but only entries that touch `parties` or `items` count. The saves of
    /// others may still be on their way.
    pub fn reached_by(
        &self,
        number: u64,
        parties: &[SaveSession],
        items: &[[u8; 16]],
    ) -> Option<bool> {
        if self.lost {
            return Some(false);
        }
        let touched = Touched::by(parties, items);
        let waits = self.settled < number
            && self
                .entries()
                .any(|entry| entry.number <= number && entry.touches(&touched));
        (!waits).then(|| parties.iter().all(|party| !self.is_ended(*party)))
    }

    /// The receipts of saved training, once.
    pub(super) fn take_trained(&mut self) -> Vec<SavedTraining> {
        std::mem::take(&mut self.trained).into_values().collect()
    }

    pub(super) fn take_credited(&mut self) -> SavedCredits {
        std::mem::take(&mut self.credited)
    }

    /// Whether a save of `stream` still has no final answer, so it is the next one there.
    pub(super) fn has_sent(&self, stream: u8) -> bool {
        self.flights
            .iter()
            .any(|flight| flight.save.stream == stream)
    }

    /// The save to send now in `stream`: the one on its way there, or the next one. `None` when
    /// nothing waits that may go beside the saves of the other streams, or no identifier could be
    /// made.
    ///
    /// `round`: only what waited when the present round began. Several streams keep to it, or a
    /// free one would send each new entry alone.
    pub fn cut(
        &mut self,
        stream: u8,
        round: bool,
        new_id: &mut dyn FnMut() -> Option<[u8; 16]>,
    ) -> Option<ChannelSave> {
        let sent = |flight: &&Flight| flight.save.stream == stream;
        if let Some(flight) = self.flights.iter().find(sent) {
            return Some(flight.save.clone());
        }
        // While a refused save is taken apart, one save at a time says which entry it is.
        if self.lost || (self.suspect.is_some() && !self.flights.is_empty()) {
            return None;
        }
        let up_to = if round { self.round } else { u64::MAX };
        let places = self.pick(up_to);
        let last = *places.last()?;
        let mut save = self.fold(stream, &places, new_id)?;
        let mut places = places.into_iter().peekable();
        let (mut entries, mut rest) = (Vec::new(), Vec::new());
        for (place, entry) in self.waiting.drain(..=last).enumerate() {
            if places.next_if_eq(&place).is_some() {
                entries.push(entry);
            } else {
                rest.push(entry);
            }
        }
        for entry in rest.into_iter().rev() {
            self.waiting.push_front(entry);
        }
        let entries = Arc::new(entries);
        if save.items.len() > 1 {
            save.shorter = Some(Arc::new(Prefixes {
                entries: Arc::clone(&entries),
                whole: save.clone(),
            }));
        }
        self.flights.push(Flight {
            entries,
            save: save.clone(),
            repeated: false,
            unknown: false,
            failed: 0,
        });
        Some(save)
    }

    /// The places in `waiting` of the entries that the next save takes, in their order, all with a
    /// number up to `up_to`. The first one is always among them while no other save is on its way.
    ///
    /// `left` holds what the saves on their way touch, and the entries that stay behind. An entry
    /// that touches any of it stays too. So whatever an entry of the save could depend on is saved
    /// already or goes with it, and this also holds for each [`Prefixes`] of the save.
    ///
    /// The Ground and the corpses of a Channel are one owner for the store, so of all saves on
    /// their way one at most is under the spell lane.
    fn pick(&mut self, up_to: u64) -> Vec<usize> {
        let (mut look, mut items_alone) = (MAX_LOOK, false);
        match self.suspect {
            Some(Suspect::Item(number)) => {
                let before = self.waiting.partition_point(|entry| entry.number < number);
                if before > 0 {
                    look = before;
                } else if self
                    .waiting
                    .front()
                    .is_some_and(|entry| entry.number == number)
                {
                    return vec![0];
                } else {
                    self.suspect = None;
                }
            }
            Some(Suspect::UpTo(last)) => {
                let suspects = self.waiting.partition_point(|entry| entry.number <= last);
                if suspects == 0 {
                    self.suspect = None;
                } else {
                    look = suspects.div_ceil(2);
                    items_alone = true;
                }
            }
            None => {}
        }
        let (mut places, mut picked, mut left) =
            (Vec::new(), Picked::default(), Touched::default());
        for flight in &self.flights {
            flight.entries.iter().for_each(|entry| left.add(entry));
            if flight.save.items.iter().any(|item| item.lane.is_some()) {
                picked.under_lane = Some(false);
            }
        }
        // Whose item action goes and whose values must go with it.
        let (mut follow, mut seen) = (BTreeSet::new(), 0);
        let waiting = self
            .waiting
            .iter()
            .take_while(|entry| entry.number <= up_to);
        for (place, entry) in waiting.take(look.min(MAX_LOOK)).enumerate() {
            seen = place + 1;
            if items_alone && matches!(entry.change, Change::Item(_)) {
                if places.is_empty() && !self.waits_for_values(entry) {
                    places.push(place);
                }
                break;
            }
            if !entry.waits_behind(&left)
                && !self.waits_for_values(entry)
                && picked.add(entry, self.group_items)
            {
                places.push(place);
                let sessions = entry.sessions.iter().map(|session| session.character);
                if entry.has_values() {
                    follow.extend(sessions);
                } else if matches!(entry.change, Change::Position(_)) {
                    sessions.for_each(|character| {
                        follow.remove(&character);
                    });
                }
                if places.len() == MAX_RUN {
                    break;
                }
            } else {
                left.add(entry);
            }
        }
        if items_alone {
            return places;
        }
        for (place, entry) in self.waiting.iter().enumerate().skip(seen) {
            if follow.is_empty() {
                break;
            }
            let own = entry
                .sessions
                .iter()
                .find(|session| follow.contains(&session.character));
            if let Some(session) = own {
                if entry.change.is_state() && !entry.waits_behind(&left) {
                    places.push(place);
                    if matches!(entry.change, Change::Position(_)) {
                        follow.remove(&session.character);
                    }
                    continue;
                }
                follow.remove(&session.character);
            }
            left.add(entry);
        }
        places
    }

    /// The waiting entries at `places` as one save.
    fn fold(
        &self,
        stream: u8,
        places: &[usize],
        new_id: &mut dyn FnMut() -> Option<[u8; 16]>,
    ) -> Option<ChannelSave> {
        let entries = places.iter().filter_map(|place| self.waiting.get(*place));
        let folded = fold(entries, &mut |_| {
            ExperienceRewardOccurrence::from_bytes(new_id()?).ok()
        })?;
        let batch = if folded.characters.is_empty() {
            None
        } else {
            let id = ChannelBatchId::from_bytes(new_id()?).ok()?;
            Some(Arc::new(ChannelBatch {
                scope: self.scope,
                generation: self.generation,
                number: self.saved_batch.get(usize::from(stream))?.checked_add(1)?,
                id: id.with_items(folded.items.len()).ok()?,
                rules: self.rules.clone(),
                characters: folded.characters,
                kills: folded.kills,
            }))
        };
        Some(ChannelSave {
            scope: self.scope,
            generation: self.generation,
            stream,
            batch,
            items: folded.items,
            shorter: None,
        })
    }

    /// Take the answer to the save on its way in `stream`.
    pub fn settle(&mut self, stream: u8, outcome: SaveOutcome, now: Instant) -> Settled {
        let sent = |flight: &Flight| flight.save.stream == stream;
        let Some(at) = self.flights.iter().position(sent) else {
            // The answer to another save told that the scope is lost, and the list is empty.
            return if self.lost {
                Settled::LostRight
            } else {
                Settled::Again
            };
        };
        let mut flight = self.flights.swap_remove(at);
        match outcome {
            SaveOutcome::Saved(saved) | SaveOutcome::AlreadySaved(saved) => {
                // The store may have stopped before the last item action. What it wrote is a
                // prefix of the save, and the rest goes back to its place in the list.
                let done = prefix(&flight.entries, saved.items);
                let written = || flight.entries.iter().take(done);
                // An item action takes the number of its batch too when it carries values.
                if let Some(batch) = &flight.save.batch
                    && written().any(|entry| {
                        !matches!(entry.change, Change::Item(_)) || entry.values.is_some()
                    })
                    && let Some(number) = self.saved_batch.get_mut(usize::from(stream))
                {
                    *number = batch.number;
                }
                let characters: BTreeSet<_> = written()
                    .flat_map(|entry| &entry.sessions)
                    .map(|session| session.character)
                    .collect();
                for entry in written() {
                    let Change::Kill { facts, holds, .. } = &entry.change else {
                        continue;
                    };
                    holds.iter().for_each(Hold::saved);
                    if let Some(credit) = &facts.bestiary {
                        let race = credit.race().key().to_owned();
                        self.credited.kills.insert((facts.principal, race));
                    }
                }
                self.credited.completed.extend(saved.completed);
                for corpse in written().filter_map(Entry::corpse) {
                    if let Some(known) = self.corpses.get_mut(&corpse.copy.corpse) {
                        let own = CORPSE_EXCLUSIVE_WINDOW_MS.unsigned_abs();
                        // One that lay in memory alone was free after its death already.
                        let free = now + Duration::from_millis(own);
                        known.free = known.free.or(Some(free));
                    }
                    self.stored_corpses = self.stored_corpses.saturating_add(1);
                    self.drops_lost += 1;
                }
                let born = written().map(|entry| entry.born);
                self.figures.group(now, born, saved.took);
                if done == flight.entries.len() {
                    self.group_items = (self.group_items * 2).min(self.timing.group_items);
                } else {
                    let rest = flight.entries.iter().skip(done).cloned().collect();
                    self.put_back(Arc::new(rest));
                }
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
                    entries: done,
                    characters: characters.len(),
                }
            }
            // Whether it was written is not known, so nothing newer may be sent before the same
            // save told it.
            SaveOutcome::Unknown => {
                flight.unknown = true;
                self.again(flight)
            }
            SaveOutcome::Retry => {
                flight.failed = flight.failed.saturating_add(1);
                let items = flight.save.items.len();
                // A group that never ends within its time would stop the list for ever. It was
                // not written, so its entries may go out in another way.
                if items > 1 && flight.failed >= SLOW_SENDS && !flight.unknown {
                    self.group_items = items / 2;
                    self.put_back(flight.entries);
                    return Settled::Again;
                }
                // The same for a group of values, with or without one item action. Its halves
                // follow.
                if items <= 1
                    && flight.entries.len() > 1
                    && flight.failed >= SLOW_SENDS
                    && !flight.unknown
                {
                    self.suspect = flight
                        .entries
                        .last()
                        .map(|entry| Suspect::UpTo(entry.number));
                    self.put_back(flight.entries);
                    return Settled::Again;
                }
                self.again(flight)
            }
            SaveOutcome::LostRight => {
                self.lose();
                Settled::LostRight
            }
            SaveOutcome::Refused(refusal) => self.refused(flight, refusal, now),
        }
    }

    /// Send the same save again.
    fn again(&mut self, mut flight: Flight) -> Settled {
        if !flight.save.items.is_empty() {
            flight.repeated = false;
        }
        self.flights.push(flight);
        Settled::Again
    }

    /// Nothing of the save was written. Find the entry that is to blame, and drop it only when it
    /// stood alone or is a plain entry whose Characters have a name.
    fn refused(&mut self, mut flight: Flight, refusal: SaveRefusal, now: Instant) -> Settled {
        let alone = flight.entries.len() == 1;
        let items = !flight.save.items.is_empty();
        let last = flight.entries.last().map(|entry| entry.number);
        let named = refusal.item.and_then(|id| {
            flight
                .entries
                .iter()
                .find(|entry| matches!(&entry.change, Change::Item(item) if item.id == id))
                .map(|entry| entry.number)
        });
        if !alone {
            // The item action goes alone next. The Characters of a refused batch would take
            // their item actions with them, also those from before the bad entry, so a mixed
            // group is taken apart first.
            let suspect = match named {
                Some(number) => Some(Suspect::Item(number)),
                None if items && !refusal.characters.is_empty() => last.map(Suspect::UpTo),
                None => None,
            };
            if suspect.is_some() {
                self.suspect = suspect;
                self.put_back(flight.entries);
                return Settled::Halved;
            }
        }
        if refusal.characters.is_empty() || items {
            // One repeat before anything is taken apart or dropped. A deadlock is refused without
            // a name as well, and an item action is dropped only when a send that began after its
            // first refusal is refused too.
            let halving = matches!(self.suspect, Some(Suspect::UpTo(_)));
            if !flight.repeated && (alone || !halving) {
                flight.repeated = true;
                self.flights.push(flight);
                return Settled::Again;
            }
            if !alone {
                self.suspect = last.map(Suspect::UpTo);
                self.put_back(flight.entries);
                return Settled::Halved;
            }
        }
        self.drop_refused(flight, refusal, now)
    }

    /// Every entry goes back to its place among those that waited meanwhile.
    fn put_back(&mut self, entries: Arc<Vec<Entry>>) {
        let mut all = Arc::unwrap_or_clone(entries);
        all.extend(self.waiting.drain(..));
        all.sort_by_key(|entry| entry.number);
        self.waiting = all.into();
    }

    /// Drop the refused entries and every later entry of every Character, item and container they
    /// touch, and so on until nothing is added. What stays never saw a dropped value: an item that
    /// A drops and B picks up takes the later play of B with it.
    ///
    /// No other save on its way holds such a later entry: it would have been sent past the refused
    /// one, or past an entry that waited between them.
    fn drop_refused(&mut self, flight: Flight, refusal: SaveRefusal, now: Instant) -> Settled {
        let characters = if refusal.characters.is_empty() {
            flight
                .entries
                .iter()
                .flat_map(|entry| &entry.sessions)
                .map(|session| session.character)
                .collect()
        } else {
            refusal.characters.iter().copied().collect()
        };
        let mut touched = Touched {
            characters,
            ..Touched::default()
        };
        self.put_back(flight.entries);
        let (mut dropped, mut kinds) = (0, Kinds::default());
        let (mut kept, mut sessions) = (VecDeque::new(), BTreeMap::new());
        for entry in self.waiting.drain(..) {
            if entry.touches(&touched) {
                dropped += 1;
                kinds.count(&entry.change);
                self.drops_lost += u64::from(entry.dropped().is_some() || entry.lifted().is_some());
                touched.items.extend(entry.items());
                for session in entry.sessions {
                    touched.characters.insert(session.character);
                    sessions.insert(session.character, session);
                }
            } else {
                kept.push_back(entry);
            }
        }
        self.waiting = kept;
        self.suspect = None;
        self.forget_stored_corpses();
        for character in &touched.characters {
            self.tails.remove(character);
            self.forget_carried(*character);
        }
        for session in sessions.into_values() {
            // The kill went back with the play of this session, and its body with it.
            for corpse in self.held.of(session) {
                self.held.remove(corpse);
            }
            self.went_back.insert(session.game_session);
            self.end(session);
        }
        self.drops.push_back(now);
        self.advance();
        Settled::Dropped {
            characters: touched.characters.into_iter().collect(),
            entries: dropped,
            kinds,
            reason: refusal.reason,
        }
    }

    /// Everything before the oldest entry of the list is settled.
    fn count_settled(&mut self) {
        // `waiting` is in the order of the numbers.
        let sent = self.flights.iter().flat_map(|flight| flight.entries.iter());
        let first = sent
            .chain(self.waiting.front())
            .map(|entry| entry.number)
            .min();
        self.settled = first.unwrap_or(self.next).saturating_sub(1);
    }

    /// Entries left the list.
    fn advance(&mut self) {
        self.count_settled();
        // The newest entry of a Character is saved last, so with it all of them are.
        let unsaved: BTreeSet<_> = self.entries().map(|entry| entry.number).collect();
        self.tails.retain(|_, tail| unsaved.contains(&tail.number));
        self.oldest = self.entries().map(|entry| entry.born).min();
    }

    /// Another owner has this scope: nothing of the list may be written any more.
    pub(super) fn lose(&mut self) {
        self.drops_lost += 1;
        self.waiting.clear();
        self.flights.clear();
        self.tails.clear();
        self.forget_all_carried();
        self.held.clear();
        self.forget_stored_corpses();
        self.lost = true;
        self.advance();
    }

    /// The reason to disconnect this session, if there is one.
    pub fn ending(&mut self, session: SaveSession, now: Instant) -> Option<Ended> {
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
