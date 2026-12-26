//! One background save of a Channel or an Instance: the play of many Characters in one
//! PostgreSQL transaction (DUR-02 section 6.1, channel memory save design 2.3, 3 and 8.2).
//!
//! The runtime owner keeps one ordered list of what happened. A [`ChannelBatch`] is a part of
//! that list, folded: repeated values of one Character are one value, all kill rewards of one
//! Character are one XP receipt. It is written completely or not at all. Whatever an entry could
//! depend on, an earlier one of the same Character, item or container, is saved before it or with
//! it. So a crash never takes one Character back behind another one that he dealt with.
//!
//! Three things keep a save from writing twice or too late:
//!
//! - its number. The save first locks the row of its stream of numbers, `game_channel_batches` or
//!   `game_channel_batch_streams`. Its own id there means that an earlier, unanswered send of it
//!   was committed; anything but the number before it means that another owner saves this scope
//!   now. With several write connections a scope has several streams, and saves of different
//!   streams have no Character and no item in common;
//! - the session, lease and scope generation of each Character. The connection generation is left
//!   out on purpose: a short reconnect keeps the same play;
//! - the stored values. XP and skills are written only over the values they started from, a
//!   position only over an older one, conditions only over a snapshot taken before them. So a
//!   save never covers a newer value that was committed at once.
mod bestiary;
mod store;
mod write;

pub use store::{ChannelStore, DurableChannelStore, LastSaves, OpenFailure, SaveOutcome};

use super::bestiary_progress::BestiaryCredit;
use super::character_build::{
    BuildFormula, BuildOccurrence, DurableBuildState, MAX_BUILD_LEVEL, MIN_SKILL_LEVEL,
};
use super::character_condition_snapshot::CharacterConditionSnapshot;
use super::character_last_position::LastPositionRecord;
use super::character_progression::{
    CharacterProgressionError, ExperienceRewardOccurrence, policy_digest,
};
use super::hunting_xp::HuntingXpModifiers;
use super::item_queue::{GroupKeys, QueuedItem};
use super::item_transfer::CurrentCharacterItemFence;
use super::party_kill_xp::decoded_death_scope;
use crate::domain::progression::{
    CurrentProgressionSnapshot, FiniteProgressionPolicy, ProgressionOperation,
    ProgressionRevisionContext, calculate_progression,
};
use crate::domain::{CharacterId, CharacterRevision};
use crate::foundation::{GameSessionId, RuntimeScopeRefV1, ScopeOwnershipGeneration};
use oteryn_simulation_determinism::ExactI64;
use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

type Result<T> = std::result::Result<T, CharacterProgressionError>;

const INVALID: CharacterProgressionError = CharacterProgressionError::InvalidInput;
/// The most saves of one scope at once: one for each write connection but the one that is kept for
/// waiting players. Each has its own stream of numbers (migration 5286).
pub const SAVE_STREAMS: usize = 63;
/// The most Characters and kills of one save. A longer list is saved in several.
pub const MAX_BATCH_CHARACTERS: usize = 1_024;
pub const MAX_BATCH_KILLS: usize = 2_048;
/// The most item actions of one save. Each is about a dozen statements, so with a few milliseconds
/// for each statement a full group still ends well within one attempt. Drops, pickups, loot and
/// corpses share a save as all others do.
pub const MAX_GROUP_ITEMS: usize = 64;
/// So long after a group took the admission relations it starts no other item action. It commits
/// what is written, and the rest follows as the next group: nobody can enter, leave or act
/// anywhere in the database while a group holds that lock.
pub const GROUP_TIME: Duration = Duration::from_millis(50);
/// A longer group could not end within one attempt.
pub const MAX_GROUP_TIME: Duration = Duration::from_secs(1);

/// How much one save takes. The defaults are the values above.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GroupLimits {
    /// The most item actions, [`MAX_GROUP_ITEMS`] at most. One saves each action alone.
    pub items: usize,
    /// Used in the place of [`GROUP_TIME`], [`MAX_GROUP_TIME`] at most.
    pub time: Duration,
}

impl Default for GroupLimits {
    fn default() -> Self {
        Self {
            items: MAX_GROUP_ITEMS,
            time: GROUP_TIME,
        }
    }
}

impl GroupLimits {
    #[must_use]
    pub fn valid(self) -> bool {
        (1..=MAX_GROUP_ITEMS).contains(&self.items)
            && (Duration::from_millis(1)..=MAX_GROUP_TIME).contains(&self.time)
    }
}
/// A full rest: 42 hours.
const FULL_STAMINA_MINUTES: u16 = 2_520;

/// The identity of one save (UUIDv7). A resend of the same save keeps it.
///
/// Its last byte counts the item actions of the save. A save that stopped at [`GROUP_TIME`] is
/// stored under the count that it reached, so a resend after a lost answer reads how far it came.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ChannelBatchId([u8; 16]);

impl ChannelBatchId {
    pub fn from_bytes(bytes: [u8; 16]) -> Result<Self> {
        if bytes[6] >> 4 != 7 || bytes[8] & 0xc0 != 0x80 {
            return Err(INVALID);
        }
        Ok(Self(bytes))
    }

    /// The identity of the same save with only its first `items` item actions.
    pub fn with_items(mut self, items: usize) -> Result<Self> {
        self.0[15] = u8::try_from(items).map_err(|_| INVALID)?;
        Ok(self)
    }

    /// How many item actions the save `other` has, when it is this save, complete or shorter.
    #[must_use]
    pub fn items_of(self, other: Self) -> Option<usize> {
        let [own @ .., _] = self.0;
        let [others @ .., items] = other.0;
        (own == others).then_some(usize::from(items))
    }

    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; 16] {
        &self.0
    }
}

/// The session under which the play of a Character happened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SaveSession {
    pub character: CharacterId,
    pub game_session: GameSessionId,
    pub lease_generation: u64,
}

impl SaveSession {
    /// The session that `fence` names, whichever connection it has now.
    #[must_use]
    pub const fn of(fence: &CurrentCharacterItemFence) -> Self {
        Self {
            character: fence.character_id,
            game_session: fence.game_session_id,
            lease_generation: fence.character_lease_generation,
        }
    }
}

/// A level with the total experience it belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExperiencePoint {
    pub level: u32,
    pub total: i64,
}

/// The experience policy of the running content, without its table size.
pub trait ExperienceRules: Send + Sync {
    /// The level and total after `amount` more experience.
    fn award(&self, from: ExperiencePoint, amount: i64) -> Result<ExperiencePoint>;
    fn digest(&self) -> Result<[u8; 32]>;
    fn context(&self) -> &ProgressionRevisionContext<String>;
    fn policy_revision(&self) -> &str;
    fn reward_revision(&self) -> &str;
}

impl<const N: usize> ExperienceRules for FiniteProgressionPolicy<String, N> {
    fn award(&self, from: ExperiencePoint, amount: i64) -> Result<ExperiencePoint> {
        let staged = calculate_progression(
            &CurrentProgressionSnapshot {
                level: from.level,
                total_experience: ExactI64::new(from.total),
                skill_progression: (),
                magic_progression: (),
            },
            &self.context,
            &self.policy_revision,
            &ProgressionOperation::AwardExperience {
                source_occurrence: (),
                reward_revision: self.reward_revision.clone(),
                amount: ExactI64::new(amount),
            },
            self,
        )
        .map_err(CharacterProgressionError::Calculation)?;
        Ok(ExperiencePoint {
            level: staged.level_after,
            total: staged.experience_after.get(),
        })
    }

    fn digest(&self) -> Result<[u8; 32]> {
        policy_digest(self)
    }

    fn context(&self) -> &ProgressionRevisionContext<String> {
        &self.context
    }

    fn policy_revision(&self) -> &str {
        &self.policy_revision
    }

    fn reward_revision(&self) -> &str {
        &self.reward_revision
    }
}

/// All kill rewards of one Character in one save, as one receipt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExperienceGroup {
    pub occurrence: ExperienceRewardOccurrence,
    pub before: ExperiencePoint,
    pub after: ExperiencePoint,
    pub rewards: Vec<(ExperienceRewardOccurrence, i64)>,
}

/// Skill and magic tries and the stamina of the hunt, from the last saved values to the new ones.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrainingChange {
    occurrence: BuildOccurrence,
    before: DurableBuildState,
    after: DurableBuildState,
    stamina: (u16, u16),
    formula_digest: [u8; 32],
    content_revision: String,
}

impl TrainingChange {
    /// `stamina` is the value before and after. Tries never fall and hunting never gains stamina.
    pub fn new(
        occurrence: BuildOccurrence,
        before: DurableBuildState,
        after: DurableBuildState,
        stamina: (u16, u16),
        formula: &dyn BuildFormula,
    ) -> Result<Self> {
        if stamina.0 > FULL_STAMINA_MINUTES
            || stamina.1 > stamina.0
            || (before == after && stamina.0 == stamina.1)
            || !trains(&before, &after)
            || !normalized(formula, &after)
        {
            return Err(INVALID);
        }
        Ok(Self {
            occurrence,
            before,
            after,
            stamina,
            formula_digest: formula.digest(),
            content_revision: formula.content_revision().to_owned(),
        })
    }

    #[must_use]
    pub const fn before(&self) -> &DurableBuildState {
        &self.before
    }

    #[must_use]
    pub const fn after(&self) -> &DurableBuildState {
        &self.after
    }

    #[must_use]
    pub const fn occurrence(&self) -> BuildOccurrence {
        self.occurrence
    }

    /// This change and the `next` one as one. `None` when `next` does not start where this ends.
    /// The next occurrence stays: the owner waits for the receipt of its newest checkpoint.
    #[must_use]
    pub fn then(&self, next: &Self) -> Option<Self> {
        (self.after == next.before
            && self.stamina.1 == next.stamina.0
            && self.formula_digest == next.formula_digest
            && self.content_revision == next.content_revision)
            .then(|| Self {
                before: self.before.clone(),
                stamina: (self.stamina.0, next.stamina.1),
                ..next.clone()
            })
    }
}

/// The rule of `BuildCause::Training`, which the database trigger repeats. The encoding of old
/// mana progress may only be replaced, together with a change of the magic level.
fn trains(before: &DurableBuildState, after: &DurableBuildState) -> bool {
    before.vocation() == after.vocation()
        && after.magic() >= before.magic()
        && after
            .skills()
            .iter()
            .zip(before.skills())
            .all(|(after, before)| *after >= before)
        && (before.legacy_mana() == after.legacy_mana()
            || (before.legacy_mana() && before.magic() != after.magic()))
}

/// No family may hold progress that already pays for its next level.
fn normalized(formula: &dyn BuildFormula, state: &DurableBuildState) -> bool {
    std::iter::once(state.magic())
        .chain(state.skills())
        .enumerate()
        .all(|(family, (level, progress))| {
            let floor = if family == 0 { 0 } else { MIN_SKILL_LEVEL };
            let required = |level| {
                formula.stored_required(state.legacy_mana(), state.vocation(), family, level)
            };
            (floor.saturating_add(1)..=level).all(|level| required(level).is_some())
                && (level >= MAX_BUILD_LEVEL
                    || required(level + 1).is_none_or(|required| progress < required))
        })
}

/// The last position, with HP, mana and rest in the same record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PositionValue {
    pub write_sequence: u64,
    pub record: LastPositionRecord,
}

/// The conditions and cooldowns, and when they were read from the running game.
#[derive(Debug, Clone)]
pub struct ConditionValue {
    pub taken_at: Instant,
    pub snapshot: CharacterConditionSnapshot,
}

/// Everything one save writes for one Character.
#[derive(Debug, Clone)]
pub struct CharacterSave {
    pub session: SaveSession,
    pub experience: Option<ExperienceGroup>,
    pub training: Option<TrainingChange>,
    pub position: Option<PositionValue>,
    pub conditions: Option<ConditionValue>,
}

impl CharacterSave {
    #[must_use]
    pub const fn new(session: SaveSession) -> Self {
        Self {
            session,
            experience: None,
            training: None,
            position: None,
            conditions: None,
        }
    }
}

/// The part of one Character in a kill.
#[derive(Debug, Clone)]
pub struct KillMember {
    pub session: SaveSession,
    /// The share before prey, boost and stamina.
    pub raw_share: i64,
    pub shared: bool,
    pub party: Option<([u8; 16], u64)>,
    pub modifiers: HuntingXpModifiers,
    /// The reward and its amount. `None` when stamina took all of it.
    pub reward: Option<(ExperienceRewardOccurrence, i64)>,
}

/// The death that a group of Characters is rewarded for.
#[derive(Debug, Clone)]
pub struct KillFacts {
    pub death_key: Vec<u8>,
    pub principal: CharacterId,
    pub creature: String,
    pub base_xp: i64,
    pub death_at_us: u64,
    pub shared: bool,
    pub party: Option<([u8; 16], u64)>,
    /// In Character order, each Character once.
    pub members: Vec<KillMember>,
    /// The kill in the Bestiary of `principal`. `None` when it does not count, or when the settle
    /// of the kill writes it.
    pub bestiary: Option<BestiaryCredit>,
}

impl KillFacts {
    /// The checks of the direct writer that need no database.
    pub fn valid(&self, scope: RuntimeScopeRefV1, generation: ScopeOwnershipGeneration) -> bool {
        decoded_death_scope(&self.death_key) == Some((scope, generation.get()))
            && (1..=50).contains(&self.members.len())
            && self
                .members
                .is_sorted_by(|a, b| a.session.character < b.session.character)
            && self
                .members
                .iter()
                .any(|member| member.session.character == self.principal)
            && !self.creature.is_empty()
            && self.creature.len() <= 256
            && self.base_xp >= 0
            && i64::try_from(self.death_at_us / 1_000).is_ok()
            && (!self.shared || self.party.is_some())
            && (self.bestiary.is_none() || matches!(scope, RuntimeScopeRefV1::Channel { .. }))
            && self.members.iter().all(|member| {
                member.session.lease_generation > 0
                    && member.raw_share >= 0
                    && (!member.shared || member.party.is_some())
                    && member.reward.is_none_or(|(_, amount)| amount > 0)
            })
    }
}

/// One save, ready to be written. A resend passes the same value again.
pub struct ChannelBatch {
    pub scope: RuntimeScopeRefV1,
    pub generation: ScopeOwnershipGeneration,
    /// One more than the last saved number of its stream.
    pub number: u64,
    pub id: ChannelBatchId,
    /// Needed when a Character has experience or a Bestiary kill in this save.
    pub rules: Option<Arc<dyn ExperienceRules>>,
    /// In Character order, each Character once.
    pub characters: Vec<CharacterSave>,
    pub kills: Vec<KillFacts>,
}

impl ChannelBatch {
    /// The rules that hold for every save whatever the database contains.
    #[must_use]
    pub fn valid(&self) -> bool {
        let mut rewards = BTreeSet::new();
        self.number > 0
            && i64::try_from(self.number).is_ok()
            && (1..=MAX_BATCH_CHARACTERS).contains(&self.characters.len())
            && self.kills.len() <= MAX_BATCH_KILLS
            && self
                .characters
                .is_sorted_by(|a, b| a.session.character < b.session.character)
            && self.characters.iter().all(|character| {
                character.session.lease_generation > 0
                    && character.experience.as_ref().is_none_or(|group| {
                        self.rules
                            .as_ref()
                            .is_some_and(|rules| group_valid(group, &**rules))
                            && rewards.insert(group.occurrence)
                            && group
                                .rewards
                                .iter()
                                .all(|(occurrence, _)| rewards.insert(*occurrence))
                    })
                    // An Instance saves neither: entry and return own the placement.
                    && (matches!(self.scope, RuntimeScopeRefV1::Channel { .. })
                        || (character.position.is_none() && character.conditions.is_none()))
                    && character.position.as_ref().is_none_or(|position| {
                        position.write_sequence > 0
                            && position.record.world_id == self.scope.world_id()
                    })
                    && character.conditions.as_ref().is_none_or(|conditions| {
                        conditions.snapshot.lease_generation == character.session.lease_generation
                    })
            })
            && (self.rules.is_some() || self.kills.iter().all(|kill| kill.bestiary.is_none()))
            && self.kills_match_groups()
    }

    /// The Characters whose progression this save moves on.
    fn progressing(&self) -> BTreeSet<CharacterId> {
        let changed = self
            .characters
            .iter()
            .filter(|save| save.experience.is_some() || save.training.is_some())
            .map(|save| save.session.character);
        let credited = self.kills.iter().filter(|kill| kill.bestiary.is_some());
        changed.chain(credited.map(|kill| kill.principal)).collect()
    }

    /// Each reward of a kill is in the group of its Character with the same amount, and each
    /// group is made of rewards of these kills only.
    fn kills_match_groups(&self) -> bool {
        let grouped: BTreeSet<_> = self
            .characters
            .iter()
            .flat_map(|character| {
                character.experience.iter().flat_map(|group| {
                    group.rewards.iter().map(|(occurrence, amount)| {
                        (character.session.character, *occurrence, *amount)
                    })
                })
            })
            .collect();
        let mut killed = BTreeSet::new();
        self.kills.iter().all(|kill| {
            kill.valid(self.scope, self.generation)
                && kill.members.iter().all(|member| {
                    self.session(member.session.character) == Some(member.session)
                        && member.reward.is_none_or(|(occurrence, amount)| {
                            killed.insert((member.session.character, occurrence, amount))
                        })
                })
        }) && killed == grouped
    }

    fn session(&self, character: CharacterId) -> Option<SaveSession> {
        self.characters
            .binary_search_by_key(&character, |save| save.session.character)
            .ok()
            .and_then(|index| self.characters.get(index))
            .map(|save| save.session)
    }
}

/// One physical transaction of the saver: entries of the list with nothing before them that they
/// could depend on. Each of its item actions is
/// written by its own statements, in list order, and its plain entries are folded into one batch
/// that follows them. All of it is committed or none.
///
/// The batch has the number that proves the whole save. Without a batch each action proves itself
/// by its own receipt.
#[derive(Clone)]
pub struct ChannelSave {
    pub scope: RuntimeScopeRefV1,
    pub generation: ScopeOwnershipGeneration,
    /// The stream whose number the batch has, below [`SAVE_STREAMS`]. A resend keeps it. Two
    /// saves at once have different ones.
    pub stream: u8,
    pub batch: Option<Arc<ChannelBatch>>,
    pub items: Vec<Arc<QueuedItem>>,
    /// The shorter saves that may be committed in its place. `None` for a save that is written
    /// completely or not at all.
    pub shorter: Option<Arc<dyn ShorterSaves>>,
}

/// The entries of a save, from which a shorter one is made.
pub trait ShorterSaves: Send + Sync {
    /// Everything of the save before item action `items + 1`: the first `items` item actions and
    /// the plain entries that stand before the next one. A plain entry behind an action that is
    /// not saved may show its effect, so it is not part of it.
    fn up_to(&self, items: usize) -> Option<ChannelSave>;
}

impl From<Arc<ChannelBatch>> for ChannelSave {
    fn from(batch: Arc<ChannelBatch>) -> Self {
        Self {
            scope: batch.scope,
            generation: batch.generation,
            stream: 0,
            batch: Some(batch),
            items: Vec::new(),
            shorter: None,
        }
    }
}

impl ChannelSave {
    /// The rules that hold for every save whatever the database contains.
    #[must_use]
    pub fn valid(&self) -> bool {
        let owner = (self.scope, self.generation);
        let mut keys = GroupKeys::default();
        (self.batch.is_some() || !self.items.is_empty())
            && usize::from(self.stream) < SAVE_STREAMS
            && self
                .batch
                .as_ref()
                .is_none_or(|batch| (batch.scope, batch.generation) == owner && batch.valid())
            && self.items.len() <= MAX_GROUP_ITEMS
            && self.lane_apart()
            && self
                .items
                .iter()
                .all(|item| (item.scope, item.generation) == owner && keys.add(item))
    }

    /// The spell lane is held for item actions that need it, and for nothing that moves a revision
    /// of a Character: a save takes a revision slot before the lane, a command after it.
    fn lane_apart(&self) -> bool {
        self.items.iter().all(|item| item.lane.is_none())
            || (self.items.iter().all(|item| item.lane.is_some())
                && self.batch.as_ref().is_none_or(|batch| {
                    batch.kills.is_empty()
                        && batch
                            .characters
                            .iter()
                            .all(|save| save.experience.is_none() && save.training.is_none())
                }))
    }

    /// The save that ends before item action `items + 1`, see [`ShorterSaves`].
    #[must_use]
    pub fn up_to(&self, items: usize) -> Option<Self> {
        if items == self.items.len() {
            return Some(self.clone());
        }
        let shorter = self.shorter.as_ref()?.up_to(items)?;
        (shorter.items.len() == items && shorter.valid()).then_some(shorter)
    }
}

fn group_valid(group: &ExperienceGroup, rules: &dyn ExperienceRules) -> bool {
    let sum = group
        .rewards
        .iter()
        .try_fold(0_i64, |sum, (_, amount)| sum.checked_add(*amount));
    !group.rewards.is_empty()
        && sum.is_some_and(|sum| {
            sum > 0
                && rules
                    .award(group.before, sum)
                    .is_ok_and(|after| after == group.after)
        })
}

/// The revisions that a saved training change took. The owner closes its checkpoint with them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedTraining {
    pub character: CharacterId,
    pub occurrence: BuildOccurrence,
    pub original_revision: CharacterRevision,
    pub committed_revision: CharacterRevision,
}

/// What a committed save tells its owner.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SavedBatch {
    /// How many item actions it holds. Fewer than were sent when [`GROUP_TIME`] ended it.
    pub items: usize,
    pub training: Vec<SavedTraining>,
    /// The Characters who completed the Bestiary entry of a creature with it.
    pub completed: Vec<CharacterId>,
    /// From the first statement of its transaction until the COMMIT was answered.
    pub took: Duration,
}

/// Why a save was refused. Repeating it unchanged is refused again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveRefusal {
    /// The Characters whose play cannot be saved. Empty when the database refused the save
    /// without naming one; the owner then looks for the entry by halves.
    pub characters: Vec<CharacterId>,
    /// The item action that was refused, by its id. `None` when it was not an item action, or when
    /// that is not known.
    pub item: Option<[u8; 16]>,
    pub reason: SaveRefusalReason,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveRefusalReason {
    /// The save breaks a rule of [`ChannelSave::valid`].
    Malformed,
    /// The session or the lease of these Characters is over, or another one holds them.
    SessionEnded,
    /// The stored Character belongs to another ruleset or content revision.
    ContextChanged,
    /// The stored values are not the ones this play started from.
    ValuesChanged,
    /// These Characters wait for their respawn.
    RespawnPending,
    /// An item, its place or its owner is not what the action was planned from.
    ItemChanged,
    /// A constraint or a trigger refused the save.
    Database,
}

impl SaveRefusalReason {
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Malformed => "malformed",
            Self::SessionEnded => "session_ended",
            Self::ContextChanged => "context_changed",
            Self::ValuesChanged => "values_changed",
            Self::RespawnPending => "respawn_pending",
            Self::ItemChanged => "item_changed",
            Self::Database => "database",
        }
    }
}

#[cfg(test)]
mod tests;
