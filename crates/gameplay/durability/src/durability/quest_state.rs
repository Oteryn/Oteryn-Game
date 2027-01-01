//! Durable quest progress: tracks, quest states, receipts and reward-claim obligations
//! (QUEST-STATE-0 §3-§6 and §13, QUEST-STATE-1), over migration 0056.
//!
//! [`DurabilityRoot::commit_character_quest_transition`] commits one named transition (D35) as
//! one CharacterRevision with exactly one quest receipt, its track rows and its quest state, or
//! writes nothing and returns `STAGE_MISMATCH`, `REVISION_MISMATCH`, `OUT_OF_RANGE`,
//! `NOT_SUPPORTED` or `CAPACITY_EXCEEDED`. It is fenced exactly like
//! `commit_character_experience` (§5.3) and serializes with every Character writer on the
//! `character_root` row lock. Lock order: the recovery fence and admission relations, the
//! receipt key, the session checks, `character_root`, the obligation, the quest state, the
//! tracks by key. The Character root lock also serializes its quest XP obligations.
//!
//! The receipt is keyed by (Character, cause occurrence, transition key) and binds the request
//! only (§5.1): the same key and binding replay the first outcome without reacquiring session
//! authority; the same key under another cause kind conflicts. The binding excludes the
//! revision, so a `CharacterRevisionMismatch` reloads the cursor and retries once in the
//! revision slot (§5.2). Runtime callers reach the writer only through a
//! [`RevisionSlot`](super::character_revision_sequencer::RevisionSlot) (CHAR-REV-SEQ-1).
//!
//! An obligation cause (§5.4) consumes its `PENDING` row in the committing transaction. A
//! validation refusal sets it `REFUSED` (terminal, with its result code), or
//! `WAITING_MIGRATION` for `REVISION_MISMATCH`; nothing else is written and it is not retried.
//!
//! A transition with `experience` (QUEST-GATE-0 §5.5, QUEST-XP-1) also writes one quest XP
//! obligation (a fresh UUIDv7 occurrence, the amount and the quest's pin as provenance) in its
//! own transaction; with `QUESTGATE0-RL-10` obligations already pending it is refused whole as
//! `OUT_OF_RANGE`. [`RevisionSlot::commit_quest_transition_with_experience`](
//! super::character_revision_sequencer::RevisionSlot::commit_quest_transition_with_experience)
//! then submits the XP award in the same slot under the active progression policy; the XP writer
//! deletes the obligation, and [`request_pending_quest_experience`] requests the pending ones
//! again at admission. A refused award keeps its obligation and is reported as a defect.
//!
//! [`DurabilityRoot::read_character_quest_state`] is the admission load (§7, §12.3): the
//! tracks, quest states, pending obligations and pending quest XP obligations, bounded by
//! `QUESTSTATE0-RL-01`, `-05`, `-07`, `-08` and `QUESTGATE0-RL-10`; over a bound the load fails
//! closed.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use oteryn_gameplay_quests::quest::{
    QUESTGATE0_RL_10, QUESTSTATE0_RL_01, QUESTSTATE0_RL_05, QUESTSTATE0_RL_07,
    QUESTSTATE0_RL_08_STATES, QUESTSTATE0_RL_08_TRACKS, QuestRefusal, QuestStateCatalogue,
    QuestTrackChange, valid_quest_key, venore_predecessor,
};
use oteryn_simulation_determinism::ExactI64;
use sha2::{Digest, Sha256};
use sqlx::Row;

use super::character_authority::{ReconciledCharacterAuthority, assert_recovery_fence};
use super::character_progression::{
    CharacterProgressionError, CurrentCharacterGameplayFence, ExperienceAwardRequest,
    ExperienceCommitOutcome, ExperienceRewardOccurrence, assert_gameplay_fence, numeric_u64,
    state_matches_root, uuid_text,
};
use super::character_revision_sequencer::CharacterRevisionSequencer;
use super::db::{
    begin_semantic_transaction, commit_semantic_transaction, lock_admission_relations,
};
use super::quest_world_callback::QUEST_ITEMS;
use super::runtime_scope_assignment::NodeIncarnationProof;
use super::{DurabilityError, DurabilityRoot};
use crate::domain::progression::FiniteProgressionPolicy;
use crate::domain::{CharacterId, CharacterRevision};
use crate::foundation::{CommandId, CommandRef, GameSessionId, RuntimeScopeRefV1};

mod competitive_trial;
mod counter_alias;
pub mod escort;
mod map_marks;
pub use map_marks::{PersonalQuestMapMark, QuestMapMarksSnapshot};
pub mod npc_program;

type Result<T> = std::result::Result<T, CharacterProgressionError>;
type StoredResult<T> = std::result::Result<T, DurabilityError>;
const REQUEST_BINDING_VERSION: u8 = 1;

/// Immutable server-think data identity. Only the source owner and stored-row
/// decoder construct it; this is neither a GameSession nor a player command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SourceThinkOccurrence([u8; 16]);
impl SourceThinkOccurrence {
    fn from_bytes(value: [u8; 16]) -> Option<Self> {
        super::spell_item_transaction::uuid_v7(&value).then_some(Self(value))
    }
    pub const fn as_bytes(&self) -> &[u8; 16] {
        &self.0
    }
}

/// Deterministic server-owned physical-step identity. UUIDv8 names data in
/// the source_step namespace; it is never a session or transport command ID.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SourceStepOccurrence([u8; 16]);
impl SourceStepOccurrence {
    pub const fn as_bytes(&self) -> &[u8; 16] {
        &self.0
    }

    /// The credit one bystander gets from another player's committed Use.
    #[allow(
        dead_code,
        reason = "standalone durability suites path-load this module without the Use owner"
    )]
    pub fn nearby_use(command: CommandRef, transition: &str) -> Self {
        Self::from_binding_digest(
            Sha256::new()
                .chain_update(b"oteryn:nearby-use-credit:v1")
                .chain_update(command.game_session_id().as_bytes())
                .chain_update(command.command_id().get().to_be_bytes())
                .chain_update(transition.as_bytes())
                .finalize()
                .into(),
        )
    }

    fn from_binding_digest(digest: [u8; 32]) -> Self {
        let mut id = [0; 16];
        id.copy_from_slice(&digest[..16]);
        id[6] = (id[6] & 0x0f) | 0x80;
        id[8] = (id[8] & 0x3f) | 0x80;
        Self(id)
    }
    fn from_bytes(id: [u8; 16]) -> Option<Self> {
        (id[6] >> 4 == 8 && id[8] & 0xc0 == 0x80).then_some(Self(id))
    }
}

/// The occurrence a transition request is bound to, 1:1 with its trigger (§4 "Request").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuestCause {
    /// A proven original server-owned source lease expiry.
    ServerTimer(server_timer::QuestTimerOccurrence),
    /// A player command, such as an NPC reply (NPC-0 §5.1): its CommandRef.
    Command(CommandRef),
    /// A USE interaction: its CommandRef.
    Use(CommandRef),
    /// Server-owned committed movement revision, in its own cause namespace.
    Step(CommandRef),
    /// A reward-claim obligation (§5.4): the claim's CommandRef.
    ClaimObligation(CommandRef),
    /// An exact committed native damage occurrence, independent of player USE.
    NativeHit(native_hits::QuestHitOccurrence),
    /// A creature-death reward occurrence.
    CreatureDeath(ExperienceRewardOccurrence),
    /// A sealed actual native onThink callback, in its own occurrence namespace.
    SourceThink(SourceThinkOccurrence),
    SourceStep(SourceStepOccurrence),
    /// One exact creature translation, shared by all quest credit recipients.
    MonsterStep(SourceStepOccurrence),
    /// Another player's committed Use, which credits every player near it.
    NearbyUse(SourceStepOccurrence),
    /// The exact durable burn receipt of a committed Ground AddItem callback.
    GroundAdd([u8; 16]),
}

impl QuestCause {
    const fn kind(self) -> &'static str {
        match self {
            Self::ServerTimer(_) => "server_timer",
            Self::NativeHit(_) => "native_hit",
            Self::Command(_) => "command",
            Self::Use(_) => "use",
            Self::Step(_) => "step",
            Self::ClaimObligation(_) => "claim_obligation",
            Self::CreatureDeath(_) => "creature_death",
            Self::SourceThink(_) => "source_think",
            Self::SourceStep(_) => "source_step",
            Self::MonsterStep(_) => "monster_step",
            Self::NearbyUse(_) => "nearby_use",
            Self::GroundAdd(_) => "ground_add",
        }
    }

    /// The stored (id, ordinal): a CommandRef is (GameSessionId, CommandId), an occurrence is
    /// (occurrence, 0).
    pub(super) fn key(self) -> ([u8; 16], u64) {
        match self {
            Self::Command(command)
            | Self::Use(command)
            | Self::Step(command)
            | Self::ClaimObligation(command) => (
                *command.game_session_id().as_bytes(),
                command.command_id().get(),
            ),
            Self::ServerTimer(occurrence) => (*occurrence.as_bytes(), 0),
            Self::NativeHit(occurrence) => (*occurrence.as_bytes(), 0),
            Self::CreatureDeath(occurrence) => (*occurrence.as_bytes(), 0),
            Self::SourceThink(occurrence) => (*occurrence.as_bytes(), 0),
            Self::SourceStep(occurrence)
            | Self::MonsterStep(occurrence)
            | Self::NearbyUse(occurrence) => (*occurrence.as_bytes(), 0),
            Self::GroundAdd(transaction) => (transaction, 0),
        }
    }

    fn stored(kind: &str, id: [u8; 16], ordinal: u64) -> StoredResult<Self> {
        let invalid = |_| DurabilityError::InvalidStoredState;
        let command = || -> StoredResult<CommandRef> {
            Ok(CommandRef::new(
                GameSessionId::decode(&id).map_err(|_| DurabilityError::InvalidStoredState)?,
                CommandId::new(ordinal).map_err(|_| DurabilityError::InvalidStoredState)?,
            ))
        };
        Ok(match kind {
            "server_timer" if ordinal == 0 => {
                Self::ServerTimer(server_timer::QuestTimerOccurrence::from_bytes(id)?)
            }
            "native_hit" if ordinal == 0 => {
                Self::NativeHit(native_hits::QuestHitOccurrence::from_bytes(id)?)
            }
            "command" => Self::Command(command()?),
            "use" => Self::Use(command()?),
            "step" => Self::Step(command()?),
            "claim_obligation" => Self::ClaimObligation(command()?),
            "creature_death" if ordinal == 0 => {
                Self::CreatureDeath(ExperienceRewardOccurrence::from_bytes(id).map_err(invalid)?)
            }
            "monster_step" if ordinal == 0 => Self::MonsterStep(
                SourceStepOccurrence::from_bytes(id).ok_or(DurabilityError::InvalidStoredState)?,
            ),
            "nearby_use" if ordinal == 0 => Self::NearbyUse(
                SourceStepOccurrence::from_bytes(id).ok_or(DurabilityError::InvalidStoredState)?,
            ),
            "ground_add" if ordinal == 0 && super::spell_item_transaction::uuid_v7(&id) => {
                Self::GroundAdd(id)
            }
            "source_step" if ordinal == 0 => Self::SourceStep(
                SourceStepOccurrence::from_bytes(id).ok_or(DurabilityError::InvalidStoredState)?,
            ),
            "source_think" if ordinal == 0 => Self::SourceThink(
                SourceThinkOccurrence::from_bytes(id).ok_or(DurabilityError::InvalidStoredState)?,
            ),
            _ => return Err(DurabilityError::InvalidStoredState),
        })
    }
}

/// `request_transition(fence, character, transition_key, cause)` (§4): the fence names the
/// Character.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuestTransitionRequest {
    pub transition_key: String,
    pub cause: QuestCause,
}

/// One pending quest XP obligation (QUEST-GATE-0 §5.5): the award's occurrence and amount.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QuestXpObligation {
    pub occurrence: ExperienceRewardOccurrence,
    pub amount: i64,
}

impl QuestXpObligation {
    /// The award under the active progression policy: its context, `policy_revision` and
    /// `reward_revision` all come from `policy`, never from the quest content revision.
    #[must_use]
    pub fn award<const N: usize>(
        &self,
        policy: &FiniteProgressionPolicy<String, N>,
    ) -> ExperienceAwardRequest<N> {
        ExperienceAwardRequest {
            occurrence: self.occurrence,
            amount: ExactI64::new(self.amount),
            context: policy.context.clone(),
            policy_revision: policy.policy_revision.clone(),
            reward_revision: policy.reward_revision.clone(),
            policy: policy.clone(),
        }
    }
}

/// One committed transition: its receipt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommittedQuestTransition {
    /// Fresh-commit feedback for the primary item selected from a dragon hoard.
    pub hoard_reward: Option<String>,
    /// The ticket recorded by the selected-item consumption proof, including empty draws.
    pub reward_roll: Option<i32>,
    pub character_id: CharacterId,
    pub cause: QuestCause,
    pub transition_key: String,
    pub quest_key: String,
    pub original_character_revision: CharacterRevision,
    pub committed_character_revision: CharacterRevision,
    /// The quest state's pin (§6): its content revision and definition hash.
    pub pinned_content_revision: String,
    pub definition_hash: [u8; 32],
    pub completes: bool,
    pub changes: Vec<QuestTrackChange>,
    /// The quest XP obligation the transition wrote and that is still pending; `None` without
    /// `experience` or, on a replay, once the award consumed it.
    pub experience: Option<QuestXpObligation>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QuestTransitionOutcome {
    Committed(CommittedQuestTransition),
    AlreadyCommitted(CommittedQuestTransition),
    /// Nothing was written to the quest relations; an obligation cause keeps the code.
    Refused(QuestRefusal),
    /// The obligation is `REFUSED` or `WAITING_MIGRATION`: it is not retried and nothing is
    /// written.
    ObligationClosed,
}

/// A transition and the XP award its slot submitted for it (QUEST-GATE-0 §5.5): `None` when the
/// transition committed no pending XP obligation.
#[derive(Debug)]
pub struct QuestTransitionAward {
    pub transition: QuestTransitionOutcome,
    pub experience: Option<std::result::Result<ExperienceCommitOutcome, CharacterProgressionError>>,
}

/// One quest state as loaded at admission.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuestStateRecord {
    pub pinned_content_revision: String,
    pub definition_hash: [u8; 32],
    pub completed: bool,
}

/// One open obligation as loaded at admission.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuestObligationRecord {
    pub claim: CommandRef,
    pub transition_key: String,
    /// `WAITING_MIGRATION`: kept, counted toward RL-07, never re-requested here.
    pub waiting_migration: bool,
}

/// Current source-cycle progress read with the Character root at admission.
/// These facts are a snapshot, not authority for a later write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CounterQuestProgress {
    /// The counter owner's lifecycle generation, independent of save epochs.
    pub occurrence_generation: u64,
    /// A receipt completed the quest within this cycle, including trackless completion.
    pub completed: bool,
    /// Latest mission values in this cycle; excludes persistent private balances.
    pub tracks: BTreeMap<String, i64>,
}

/// Quest receipt history qualified by the Character's current World/server save.
/// This is an admission snapshot, not a current-authority or reward-MINT proof.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveEventQuestProgress {
    /// Save epoch that qualified these event receipts.
    pub reset_epoch: u64,
    /// A receipt completed the quest within this save, including trackless completion.
    pub completed: bool,
    /// Latest values written in this save, independent of permanent canonical history.
    pub tracks: BTreeMap<String, i64>,
}

/// The session copy of one Character's quest progress (§7): loaded at admission and advanced by
/// each committed receipt. Predicates read it; the writer re-checks under lock.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct QuestStateCopy {
    character_revision: Option<CharacterRevision>,
    arena_paid_rank: u8,
    arena_completed_rank: u8,
    tracks: BTreeMap<String, i64>,
    projected_initials: BTreeSet<String>,
    pirate_repeat_reported: bool,
    crystal_warlord_grants: [bool; 3],
    states: BTreeMap<String, QuestStateRecord>,
    obligations: Vec<QuestObligationRecord>,
    xp_obligations: Vec<QuestXpObligation>,
    counter_quests: BTreeMap<String, CounterQuestProgress>,
    save_events: BTreeMap<String, SaveEventQuestProgress>,
    // Definition defaults, recovered only from receipts matching the pinned profile.
    save_restart_defaults: BTreeMap<String, BTreeMap<String, i64>>,
    save_event_snapshot_valid: bool,
    save_event_epoch: Option<u64>,
    read_view: ReadView,
}

/// The last [`QuestStateCopy::read_tracks`] result. One NPC line reads it once per dialogue
/// owner, and the view holds thousands of declared tracks. It is derived from the copy, so it
/// takes no part in equality; every change of tracks or states drops it.
#[derive(Default)]
struct ReadView(std::sync::Mutex<Option<CachedTracks>>);

#[derive(Clone)]
struct CachedTracks {
    /// The catalogue's address and content revision. A session's catalogue outlives its copy.
    catalogue: (usize, String),
    tracks: Arc<BTreeMap<String, i64>>,
}

impl ReadView {
    fn get(&self, catalogue: &QuestStateCatalogue) -> Option<Arc<BTreeMap<String, i64>>> {
        let cached = self.0.lock().ok()?;
        let cached = cached.as_ref()?;
        (cached.catalogue.0 == std::ptr::from_ref(catalogue) as usize
            && cached.catalogue.1 == catalogue.content_revision())
        .then(|| Arc::clone(&cached.tracks))
    }

    fn set(&self, catalogue: &QuestStateCatalogue, tracks: &Arc<BTreeMap<String, i64>>) {
        if let Ok(mut cached) = self.0.lock() {
            *cached = Some(CachedTracks {
                catalogue: (
                    std::ptr::from_ref(catalogue) as usize,
                    catalogue.content_revision().to_owned(),
                ),
                tracks: Arc::clone(tracks),
            });
        }
    }
}

impl Clone for ReadView {
    fn clone(&self) -> Self {
        Self(std::sync::Mutex::new(
            self.0.lock().ok().and_then(|cached| cached.clone()),
        ))
    }
}

impl std::fmt::Debug for ReadView {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("ReadView")
    }
}

impl PartialEq for ReadView {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Eq for ReadView {}

const PIRATE_REPEAT_REPORT: &str = "oteryn:quest-reward/hunting-tasks/pirates/repeat-report";

impl QuestStateCopy {
    /// Merge committed arena receipts or a root-locked snapshot. Retries and old
    /// receipts cannot move a tier's journal backward.
    pub fn observe_arena_journal(&mut self, paid_rank: u8, completed_rank: u8) -> bool {
        let current = (self.arena_paid_rank, self.arena_completed_rank);
        self.arena_paid_rank = self.arena_paid_rank.max(paid_rank);
        self.arena_completed_rank = self.arena_completed_rank.max(completed_rank);
        current != (self.arena_paid_rank, self.arena_completed_rank)
    }

    /// An overlapping copy read may have preceded a now-committed arena receipt.
    pub fn retain_arena_journal(&mut self, previous: &Self) {
        self.observe_arena_journal(previous.arena_paid_rank, previous.arena_completed_rank);
    }

    /// Whether this copy contains a save-scoped profile or source-cycle quest.
    #[must_use]
    pub fn has_save_event_scope(&self) -> bool {
        !self.save_restart_defaults.is_empty()
            || self.states.keys().any(|quest| {
                oteryn_gameplay_quests::quest::authored_bindings::counter_helper_quest(quest)
                    .is_some()
            })
    }

    /// A journal observer must reload scoped facts after a World save or an
    /// unqualified receipt delta; neither refreshes this snapshot's World epoch.
    #[must_use]
    pub fn save_event_scope_needs_refresh(&self, current_epoch: Option<u64>) -> bool {
        self.has_save_event_scope()
            && (!self.save_event_snapshot_valid || self.save_event_epoch != current_epoch)
    }

    /// Save-qualified event history at admission. Counter-owned quests use
    /// `counter_quest_progress` instead. Any applied receipt invalidates this
    /// snapshot; reload it before interpreting current-save completion.
    #[must_use]
    pub fn save_event_quest_progress(&self, quest: &str) -> Option<&SaveEventQuestProgress> {
        self.save_events.get(quest)
    }

    /// Source-cycle snapshot from admission. Any applied receipt invalidates it:
    /// a receipt delta cannot establish current World lifecycle authority. Reload
    /// the copy to observe a new cycle or newly committed mission progress.
    #[must_use]
    pub fn counter_quest_progress(&self, quest: &str) -> Option<&CounterQuestProgress> {
        let helper = oteryn_gameplay_quests::quest::authored_bindings::counter_helper_quest(quest)
            .unwrap_or(quest);
        self.counter_quests.get(helper)
    }

    /// Revision read with these tracks under the Character root lock. Kill owners
    /// freeze it with a death so a later task restart cannot receive an older kill.
    #[must_use]
    pub fn character_revision(&self) -> Option<CharacterRevision> {
        self.character_revision
    }

    /// Project non-legacy initial values without manufacturing durable storage.
    /// The copy bound is checked before changing the read view.
    fn project_declared_initials(&mut self, catalogue: &QuestStateCatalogue) -> bool {
        // Most declarations use absent storage (-1). Resolve each stored quest's
        // predecessor once, then look up durable tracks only for visible defaults.
        let legacy: BTreeMap<_, _> = self
            .states
            .iter()
            .filter_map(|(quest, state)| {
                oteryn_gameplay_quests::quest::npc_rules::legacy_defaults(
                    catalogue,
                    quest,
                    &state.definition_hash,
                )
                .filter(|defaults| !defaults.is_empty())
                .map(|defaults| (quest, defaults))
            })
            .collect();
        let has_venore_stage = self.tracks.contains_key(venore_predecessor::STAGE);
        let missing: Vec<_> = catalogue
            .declared_tracks()
            .filter_map(|track| {
                let declared = legacy
                    .get(&track.quest)
                    .and_then(|defaults| defaults.get(&track.key))
                    .copied()
                    .unwrap_or(track.initial);
                let initial = if has_venore_stage {
                    venore_predecessor::inherited_value(&track.key, &self.tracks)
                        .unwrap_or(declared)
                } else {
                    declared
                };
                (initial != -1 && !self.tracks.contains_key(&track.key))
                    .then(|| (track.key.clone(), initial))
            })
            .collect();
        if self.tracks.len().saturating_add(missing.len()) > QUESTSTATE0_RL_08_TRACKS {
            return false;
        }
        self.read_view = ReadView::default();
        for (key, initial) in missing {
            self.tracks.insert(key.clone(), initial);
            self.projected_initials.insert(key);
        }
        true
    }

    fn durable_track(&self, key: &str) -> Option<&i64> {
        if self.projected_initials.contains(key) {
            None
        } else {
            self.tracks.get(key)
        }
    }

    /// Source quest doors accept any durable value except `-1`. Authored doors
    /// with a minimum require that much progress on their named track.
    #[must_use]
    pub fn meets_door_storage(&self, action: u16) -> bool {
        // Crystal201189f storages.lua:3069 / torkada.lua:63-85; source door outside the historical generated sample.
        if action == oteryn_gameplay_quests::quest::rotten_blood::ACCESS_DOOR_STORAGE {
            return self
                .durable_track(oteryn_gameplay_quests::quest::rotten_blood::ACCESS_DOOR_TRACK)
                == Some(&1);
        }
        use oteryn_gameplay_quests::quest::top_of_the_city as city;
        if action == city::JIMMY_DOOR_ACTION {
            // Characters already sent to the cellar can still return to Jimmy.
            return match self.durable_track(city::STAGE) {
                Some(1) => self.durable_track(city::PURSUIT) == Some(&city::PURSUIT_COMPLETE),
                Some(stage) => *stage >= 2,
                None => false,
            };
        }
        // The donor's numeric action names the same storage that quest authoring
        // normalizes to a named track. Resolve that identity before reading the copy.
        #[derive(serde::Deserialize)]
        struct Binding {
            action: u16,
            track: String,
            minimum: Option<i64>,
        }
        #[derive(serde::Deserialize)]
        struct Bindings {
            bindings: Vec<Binding>,
        }
        static BINDINGS: std::sync::OnceLock<Vec<Binding>> = std::sync::OnceLock::new();
        let bindings = BINDINGS.get_or_init(|| {
            serde_json::from_str::<Bindings>(include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../../tools/content-schema/world-authoring/samples/quest-door-bindings.json"
            )))
            .map(|document| document.bindings)
            .unwrap_or_default()
        });
        let binding = bindings.iter().find(|binding| binding.action == action);
        if let Some(binding) = binding
            && let Some(minimum) = binding.minimum
        {
            return self
                .durable_track(&binding.track)
                .is_some_and(|value| *value >= minimum);
        }
        binding
            .and_then(|binding| self.durable_track(&binding.track))
            .or_else(|| self.durable_track(&format!("oteryn:quest-progress/storage/{action}")))
            .is_some_and(|value| *value != -1)
    }
    /// Stored track values with supported read projections (including the Monk shrine count).
    /// Declared defaults belong to [`Self::read_tracks`], not stored progress.
    #[must_use]
    pub fn tracks(&self) -> &BTreeMap<String, i64> {
        &self.tracks
    }

    /// A bounded evaluation view of declared defaults, without adding unearned
    /// rows to the session's stored progress projection.
    pub fn read_tracks(
        &self,
        catalogue: &QuestStateCatalogue,
    ) -> Option<Arc<BTreeMap<String, i64>>> {
        if let Some(tracks) = self.read_view.get(catalogue) {
            return Some(tracks);
        }
        let mut view = self.clone();
        if !view.project_declared_initials(catalogue) {
            return None;
        }
        let tracks = Arc::new(view.tracks);
        self.read_view.set(catalogue, &tracks);
        Some(tracks)
    }

    #[must_use]
    pub fn states(&self) -> &BTreeMap<String, QuestStateRecord> {
        &self.states
    }

    /// Every open obligation, `PENDING` and `WAITING_MIGRATION`.
    #[must_use]
    pub fn obligations(&self) -> &[QuestObligationRecord] {
        &self.obligations
    }

    /// The obligations to request again (§5.4): `PENDING` only.
    pub fn pending_obligations(&self) -> impl Iterator<Item = &QuestObligationRecord> {
        self.obligations
            .iter()
            .filter(|obligation| !obligation.waiting_migration)
    }

    /// The pending quest XP obligations, requested again at admission (QUEST-GATE-0 §5.5).
    #[must_use]
    pub fn xp_obligations(&self) -> &[QuestXpObligation] {
        &self.xp_obligations
    }

    /// Apply one committed receipt of this Character. `false` (nothing applied) over
    /// `QUESTSTATE0-RL-08` or `QUESTGATE0-RL-10`: the caller then fails quest actions closed.
    #[must_use]
    pub fn apply(&mut self, committed: &CommittedQuestTransition) -> bool {
        let new_tracks = committed
            .changes
            .iter()
            .filter(|change| !self.tracks.contains_key(&change.track))
            .count()
            + usize::from(
                !self
                    .tracks
                    .contains_key(oteryn_gameplay_quests::quest::monk_shrines::COUNT_TRACK)
                    && committed.changes.iter().any(|change| {
                        change
                            .track
                            .starts_with(oteryn_gameplay_quests::quest::monk_shrines::FLAG_PREFIX)
                    }),
            );
        let new_state = usize::from(!self.states.contains_key(&committed.quest_key));
        let new_xp = committed
            .experience
            .filter(|xp| !self.xp_obligations.contains(xp));
        if self.tracks.len() + new_tracks > QUESTSTATE0_RL_08_TRACKS
            || self.states.len() + new_state > QUESTSTATE0_RL_08_STATES
            || self.xp_obligations.len() + usize::from(new_xp.is_some()) > QUESTGATE0_RL_10
        {
            return false;
        }
        self.read_view = ReadView::default();
        self.xp_obligations.extend(new_xp);
        self.pirate_repeat_reported |= committed.transition_key == PIRATE_REPEAT_REPORT;
        self.counter_quests.clear();
        self.save_events.clear();
        self.save_event_snapshot_valid = false;
        if committed.transition_key
            == oteryn_gameplay_quests::quest::shared_world_progress::save_event_restart_key(
                &committed.quest_key,
            )
        {
            // A first restart can arrive after admission. Remember only that a
            // reload is required: a receipt alone supplies neither current-save
            // authority nor the pinned profile's complete default values.
            self.save_restart_defaults
                .entry(committed.quest_key.clone())
                .or_default();
        }

        // A partial delta does not establish a coherent predecessor across a gap or
        // out-of-order replay. Reload before using such a copy as a frozen death fact.
        self.character_revision = self
            .character_revision
            .filter(|revision| *revision == committed.original_character_revision)
            .map(|_| committed.committed_character_revision);
        for change in &committed.changes {
            self.projected_initials.remove(&change.track);
            self.tracks.insert(change.track.clone(), change.after);
        }
        oteryn_gameplay_quests::quest::monk_shrines::derive_count(&mut self.tracks);
        let state = self
            .states
            .entry(committed.quest_key.clone())
            .or_insert_with(|| QuestStateRecord {
                pinned_content_revision: committed.pinned_content_revision.clone(),
                definition_hash: committed.definition_hash,
                completed: false,
            });
        state.completed |= committed.completes;
        if let QuestCause::ClaimObligation(claim) = committed.cause {
            self.obligations
                .retain(|obligation| obligation.claim != claim);
        }
        true
    }

    /// Record the refusal of an obligation's attempt: `REVISION_MISMATCH` waits for a
    /// migration, any other refusal or a closed obligation leaves the copy.
    pub fn settle_obligation(&mut self, claim: CommandRef, outcome: &QuestTransitionOutcome) {
        match outcome {
            QuestTransitionOutcome::Refused(QuestRefusal::RevisionMismatch) => {
                for obligation in &mut self.obligations {
                    if obligation.claim == claim {
                        obligation.waiting_migration = true;
                    }
                }
            }
            QuestTransitionOutcome::Refused(_) | QuestTransitionOutcome::ObligationClosed => {
                self.obligations
                    .retain(|obligation| obligation.claim != claim);
            }
            QuestTransitionOutcome::Committed(_) | QuestTransitionOutcome::AlreadyCommitted(_) => {}
        }
    }

    /// Record the outcome of a quest XP award: a receipt consumed the obligation; a refusal or
    /// an unknown outcome keeps it for the next admission.
    pub fn settle_experience(
        &mut self,
        occurrence: ExperienceRewardOccurrence,
        outcome: &std::result::Result<ExperienceCommitOutcome, CharacterProgressionError>,
    ) {
        if outcome.is_ok() {
            self.xp_obligations
                .retain(|obligation| obligation.occurrence != occurrence);
        }
    }
}

/// What one admission keeps for its session (§7, §12.3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuestAdmission {
    /// The session copy; `None` when the load failed or a bound was exceeded: quest actions of
    /// the session then fail closed, and login does not.
    pub copy: Option<QuestStateCopy>,
    /// An obligation attempt failed without an outcome: request the pending obligations again
    /// after the backoff (at most once a minute, §5.4).
    pub retry: bool,
    /// The database did not answer the load, which says nothing about the quest state: a copy
    /// the session already has stays, and the load is due again soon.
    pub unread: bool,
}

/// The admission step of fresh admission and resume: load the Character's tracks, quest states
/// and open obligations, then request each `PENDING` obligation again through the Character's
/// revision slot. Without a catalogue (no quest content loaded) the obligations stay pending.
pub async fn admit_character_quest_state<G: grizzly::GrizzlyPremiumGate>(
    sequencer: &CharacterRevisionSequencer,
    root: &DurabilityRoot,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    node: &NodeIncarnationProof,
    fence: CurrentCharacterGameplayFence,
    catalogue: Option<&Arc<QuestStateCatalogue>>,
    premium: &G,
) -> QuestAdmission {
    admit_character_quest_state_with(
        sequencer, root, authority, node, fence, catalogue, premium, true,
    )
    .await
}

/// [`admit_character_quest_state`] for a refresh: `makeshift_recovery` is false for a refresh
/// that cannot follow a Makeshift consume, which then skips the consume-receipt read
/// ([`request_pending_obligations`]).
#[allow(
    clippy::too_many_arguments,
    reason = "the admission step forwards the transaction-scoped admission authority"
)]
pub async fn admit_character_quest_state_with<G: grizzly::GrizzlyPremiumGate>(
    sequencer: &CharacterRevisionSequencer,
    root: &DurabilityRoot,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    node: &NodeIncarnationProof,
    fence: CurrentCharacterGameplayFence,
    catalogue: Option<&Arc<QuestStateCatalogue>>,
    premium: &G,
    makeshift_recovery: bool,
) -> QuestAdmission {
    let mut copy = match root
        .read_character_quest_state(authority, fence.character_id)
        .await
    {
        Ok(copy) => copy,
        Err(error) => {
            return QuestAdmission {
                copy: None,
                retry: false,
                unread: matches!(
                    error,
                    CharacterProgressionError::Unavailable(ref cause)
                        if !matches!(cause, DurabilityError::InvalidStoredState)
                ),
            };
        }
    };
    if let Some(catalogue) = catalogue
        && copy.read_tracks(catalogue).is_none()
    {
        return QuestAdmission {
            copy: None,
            retry: false,
            unread: false,
        };
    }
    match request_pending_obligations(
        sequencer,
        root,
        authority,
        node,
        fence,
        catalogue,
        premium,
        &mut copy,
        makeshift_recovery,
    )
    .await
    {
        Some(retry) => QuestAdmission {
            copy: Some(copy),
            retry,
            unread: false,
        },
        None => QuestAdmission {
            copy: None,
            retry: false,
            unread: false,
        },
    }
}

/// Request every `PENDING` obligation of `copy` once, each in the Character's revision slot,
/// and apply each outcome to `copy`. `Some(true)` when an attempt failed without an outcome
/// (retry after the backoff); `None` when a committed receipt would take `copy` over
/// `QUESTSTATE0-RL-08` (the copy is then unusable). A refusal is final (§5.4).
/// `makeshift_recovery` is true only for a refresh that may follow a Makeshift consume
/// (admission, the retry cadence, a Makeshift use): only that refresh reads its consume receipts.
#[allow(
    clippy::too_many_arguments,
    reason = "claim settlement forwards the existing transaction-scoped admission authority"
)]
pub async fn request_pending_obligations<G: grizzly::GrizzlyPremiumGate>(
    sequencer: &CharacterRevisionSequencer,
    root: &DurabilityRoot,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    node: &NodeIncarnationProof,
    fence: CurrentCharacterGameplayFence,
    catalogue: Option<&Arc<QuestStateCatalogue>>,
    premium: &G,
    copy: &mut QuestStateCopy,
    makeshift_recovery: bool,
) -> Option<bool> {
    let Some(catalogue) = catalogue else {
        return Some(false);
    };
    let pending: Vec<QuestObligationRecord> = copy.pending_obligations().cloned().collect();
    let mut retry = false;
    for obligation in pending {
        let mut slot = sequencer.acquire(fence.character_id).await;
        let outcome = slot
            .commit_quest_transition_with_admission(
                root,
                authority,
                node,
                fence,
                QuestTransitionRequest {
                    transition_key: obligation.transition_key.clone(),
                    cause: QuestCause::ClaimObligation(obligation.claim),
                },
                Arc::clone(catalogue),
                premium,
            )
            .await;
        drop(slot);
        match outcome {
            Ok(
                QuestTransitionOutcome::Committed(committed)
                | QuestTransitionOutcome::AlreadyCommitted(committed),
            ) => {
                if !copy.apply(&committed) {
                    return None;
                }
            }
            Ok(outcome) => copy.settle_obligation(obligation.claim, &outcome),
            Err(_) => retry = true,
        }
    }
    // Makeshift's immutable consume receipt is the recovery evidence. The
    // qualification track is the cursor, so recovery can replay after relog
    // and still applies the base before the final addon when both are owed.
    use oteryn_gameplay_quests::quest::reward_callbacks::{
        MAKESHIFT_BASE_USE, MAKESHIFT_FINAL_USE, MAKESHIFT_QUALIFICATION,
    };
    let keys = [MAKESHIFT_BASE_USE, MAKESHIFT_FINAL_USE];
    let qualification = |copy: &QuestStateCopy| {
        copy.tracks()
            .get(MAKESHIFT_QUALIFICATION)
            .copied()
            .unwrap_or(0)
    };
    // One read covers both transitions, and only on a refresh that may follow a consume while
    // one of them is still owed.
    if makeshift_recovery_due(makeshift_recovery, catalogue, copy) {
        match root
            .read_makeshift_consumes(authority, fence.character_id, keys)
            .await
        {
            Ok(commands) => {
                for ((key, next), command) in keys.into_iter().zip([2, 3]).zip(commands) {
                    let Some(command) = command else { continue };
                    if qualification(copy) >= next {
                        continue;
                    }
                    let mut slot = sequencer.acquire(fence.character_id).await;
                    let outcome = slot
                        .commit_quest_transition_with_admission(
                            root,
                            authority,
                            node,
                            fence,
                            QuestTransitionRequest {
                                transition_key: key.into(),
                                cause: QuestCause::Use(command),
                            },
                            Arc::clone(catalogue),
                            premium,
                        )
                        .await;
                    drop(slot);
                    match outcome {
                        Ok(
                            QuestTransitionOutcome::Committed(receipt)
                            | QuestTransitionOutcome::AlreadyCommitted(receipt),
                        ) => {
                            if !copy.apply(&receipt) {
                                return None;
                            }
                        }
                        // A refusal is final (§5.4): the final use cannot follow a refused base.
                        Ok(_) => break,
                        Err(_) => {
                            retry = true;
                            break;
                        }
                    }
                }
            }
            Err(_) => retry = true,
        }
    }
    Some(retry)
}

/// Whether a refresh reads Makeshift's consume receipts: only when the refresh may follow a
/// consume (`recover`), the catalogue serves both Makeshift transitions and the qualification
/// cursor still owes one of them. Every other refresh skips the read.
fn makeshift_recovery_due(
    recover: bool,
    catalogue: &QuestStateCatalogue,
    copy: &QuestStateCopy,
) -> bool {
    use oteryn_gameplay_quests::quest::reward_callbacks::{
        MAKESHIFT_BASE_USE, MAKESHIFT_FINAL_USE, MAKESHIFT_QUALIFICATION,
    };
    recover
        && [MAKESHIFT_BASE_USE, MAKESHIFT_FINAL_USE]
            .iter()
            .all(|key| catalogue.transition(key).is_some())
        && copy
            .tracks()
            .get(MAKESHIFT_QUALIFICATION)
            .copied()
            .unwrap_or(0)
            < 3
}

/// Request every pending quest XP obligation of `copy` once (QUEST-GATE-0 §5.5), each in the
/// Character's revision slot under the active progression `policy`, and apply each outcome to
/// `copy`. `true` when an attempt failed without an outcome (retry after the backoff). A refused
/// award keeps its obligation for the next admission and is reported as a defect.
pub async fn request_pending_quest_experience<const N: usize>(
    sequencer: &CharacterRevisionSequencer,
    root: &DurabilityRoot,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    node: &NodeIncarnationProof,
    fence: CurrentCharacterGameplayFence,
    policy: &FiniteProgressionPolicy<String, N>,
    copy: &mut QuestStateCopy,
) -> bool {
    let pending = copy.xp_obligations.clone();
    let mut retry = false;
    for obligation in pending {
        let mut slot = sequencer.acquire(fence.character_id).await;
        let outcome = slot
            .commit_quest_experience(root, authority, node, fence, &obligation, policy)
            .await;
        drop(slot);
        retry |= matches!(outcome, Err(CharacterProgressionError::Unavailable(_)));
        report_refused_experience(&outcome);
        copy.settle_experience(obligation.occurrence, &outcome);
    }
    retry
}

/// QUEST-GATE-0 §5.5: an XP refusal keeps its obligation and is a defect (a policy or revision
/// mismatch fails closed, QUEST-STATE-0 §5.2). An unknown outcome is not a refusal.
pub(super) fn report_refused_experience(
    outcome: &std::result::Result<ExperienceCommitOutcome, CharacterProgressionError>,
) {
    match outcome {
        Ok(_) | Err(CharacterProgressionError::Unavailable(_)) => {}
        Err(error) => {
            oteryn_error_codes::emit(
                "oteryn-game-server",
                &oteryn_error_codes::Line::new(
                    oteryn_error_codes::Level::Warn,
                    "durability",
                    "quest_experience_refused",
                )
                .field(
                    "reason",
                    oteryn_error_codes::FieldValue::Owned(error.to_string()),
                ),
            );
        }
    }
}

/// Insert the quest XP obligation of a committing transition: a fresh UUIDv7 occurrence (the
/// transaction's statement time and database randomness), the amount and the quest's pin.
pub mod adventurers_stone;
pub(super) mod authored_admission;
pub(super) mod capacity;
pub mod capture_pickup;
pub mod carlos_trade;
pub mod collect_outcome;
mod collection;
pub(super) mod committed_actions;
pub mod encounter_deaths;
pub mod grizzly;
pub mod grizzly_boss;
pub(super) mod ground_add;
mod hero_of_bounac;
pub mod kill_objectives;
mod lost_palace_raider;
pub mod native_doors;
pub(crate) mod native_events;
pub mod native_hit_capture;
pub mod native_hits;
pub mod native_kills;
pub(crate) mod native_observation;
mod native_prerequisites;
pub(super) mod persist;
mod planegazer_finale;
pub mod rotten_area;
pub mod rotten_blood;
pub mod rotten_blood_access;
pub mod rotten_essence;
pub mod rotten_flame;
pub mod soul_war;
pub mod soul_war_source;
pub mod source_deaths;
mod stage_refusal;
mod step_in_reuse;
pub(super) mod storage;
mod task_board_use;
pub(super) mod terrain_use;
pub use terrain_use::TerrainUseObservation;
#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests;
mod world_change_journal_rewards;
#[path = "quest_state/wrath_sleeping_dragon.rs"]
mod wrath_sleeping_dragon;

mod owned_cosmetics;
mod owned_items;
pub(super) mod travora;
mod world_access;
mod writer;
use storage::*;

/// Complete the personal journal from a qualified native catch under the craft root lock.
pub(super) async fn credit_variant_fishing(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    character: CharacterId,
    command: CommandRef,
    credit: &super::item_craft::FishingQuestCredit,
) -> StoredResult<()> {
    use oteryn_gameplay_quests::quest::{
        QuestComparison, QuestEffect, QuestEffectKind, QuestTransition,
    };
    let site = credit.site;
    let id = character.as_bytes().as_slice();
    let revision: Option<String> = sqlx::query_scalar(
        "SELECT r.character_revision::text FROM game_character_roots r
         WHERE r.character_id=encode($1,'hex')::uuid
           AND NOT EXISTS (SELECT 1 FROM game_character_quest_states q
                           WHERE q.character_id=r.character_id AND q.quest_key=$2)",
    )
    .bind(id)
    .bind(site.quest)
    .fetch_optional(&mut **tx)
    .await?;
    let Some(revision) = revision else {
        return Ok(());
    };
    if !capacity::new_state_fits(tx, character).await?
        || !capacity::tracks_fit(tx, character, &[site.track], 0).await?
    {
        return Err(DurabilityError::InvalidStoredState);
    }
    let transition = QuestTransition {
        key: site.transition.into(),
        quest: site.quest.into(),
        effects: vec![QuestEffect {
            track: site.track.into(),
            from: QuestComparison::Eq(0),
            effect: QuestEffectKind::Add(1),
        }],
        completes: true,
        experience: None,
        world_change: None,
    };
    let request = QuestTransitionRequest {
        transition_key: transition.key.clone(),
        cause: QuestCause::Command(command),
    };
    persist::persist(
        tx,
        persist::QuestWrite {
            character,
            root_revision: revision
                .parse()
                .map_err(|_| DurabilityError::InvalidStoredState)?,
            request: &request,
            transition: &transition,
            pin: &credit.pin,
            hash: &credit.hash,
            changes: &[QuestTrackChange {
                track: site.track.into(),
                before: 0,
                after: 1,
            }],
            binding: &request_binding(character, &request),
            state_exists: false,
        },
    )
    .await?;
    Ok(())
}

/// Credit an in-order Postman passage under the paid travel owner's Character root lock.
pub(super) async fn credit_postman_passage(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    fence: CurrentCharacterGameplayFence,
    command: CommandRef,
    passage: (i64, i64),
    catalogue: &QuestStateCatalogue,
) -> StoredResult<CharacterRevision> {
    use oteryn_gameplay_content::content::npc_catalogue::travel::POSTMAN_TOUR_TRACK;
    use oteryn_gameplay_quests::quest::{
        QuestComparison, QuestEffect, QuestEffectKind, QuestTransition,
    };

    let (stage, next_stage) = passage;
    let state = sqlx::query(
        "SELECT q.pinned_content_revision, q.definition_hash
         FROM game_character_quest_states q
         JOIN game_character_quest_tracks t USING (character_id, quest_key)
         WHERE q.character_id = encode($1,'hex')::uuid AND q.quest_key = $2
           AND t.track_key = $3 AND t.value = $4",
    )
    .bind(fence.character_id.as_bytes().as_slice())
    .bind(TRAVEL_STEPS.postman)
    .bind(POSTMAN_TOUR_TRACK)
    .bind(stage)
    .fetch_optional(&mut **tx)
    .await?;
    let Some(state) = state else {
        return Ok(fence.expected_character_revision);
    };
    let pin: String = state.try_get("pinned_content_revision")?;
    let hash = state
        .try_get::<Vec<u8>, _>("definition_hash")?
        .try_into()
        .map_err(|_| DurabilityError::InvalidStoredState)?;
    if catalogue.definition_hash(TRAVEL_STEPS.postman) != Some(hash)
        && oteryn_gameplay_quests::quest::npc_rules::legacy_defaults(
            catalogue,
            TRAVEL_STEPS.postman,
            &hash,
        )
        .is_none()
    {
        return Ok(fence.expected_character_revision);
    }
    let transition = QuestTransition {
        key: TRAVEL_STEPS.passage.into(),
        quest: TRAVEL_STEPS.postman.into(),
        effects: vec![QuestEffect {
            track: POSTMAN_TOUR_TRACK.into(),
            from: QuestComparison::Eq(stage),
            effect: QuestEffectKind::Add(next_stage - stage),
        }],
        completes: false,
        experience: None,
        world_change: None,
    };
    let request = QuestTransitionRequest {
        transition_key: transition.key.clone(),
        cause: QuestCause::Command(command),
    };
    let binding = request_binding(fence.character_id, &request);
    let revision = persist::persist(
        tx,
        persist::QuestWrite {
            character: fence.character_id,
            root_revision: fence.expected_character_revision.get(),
            request: &request,
            transition: &transition,
            pin: &pin,
            hash: &hash,
            changes: &[QuestTrackChange {
                track: POSTMAN_TOUR_TRACK.into(),
                before: stage,
                after: next_stage,
            }],
            binding: &binding,
            state_exists: true,
        },
    )
    .await?;
    CharacterRevision::new(revision).map_err(|_| DurabilityError::InvalidStoredState)
}

/// The caller holds the Character root lock, as do all QuestState writers.
pub(super) async fn inquisition_blessing_eligible(
    connection: &mut sqlx::PgConnection,
    character: CharacterId,
) -> std::result::Result<bool, DurabilityError> {
    Ok(sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_character_quest_tracks WHERE character_id=encode($1,'hex')::uuid AND quest_key=$2 AND track_key=$3 AND value=25)")
        .bind(character.as_bytes().as_slice()).bind(writer::WRITER.inquisition).bind(writer::WRITER.inquisition_track).fetch_one(connection).await?)
}

/// Durable source-expiry admissions and complete immutable proofs.
pub mod server_timer;

/// Private closed source union: causes alone never grant autonomous mutations.
#[derive(Debug, Clone)]
pub(super) enum QuestSourceAction {
    SoulWar(Box<soul_war_source::SoulWarSourceAction>),
    RottenArea(rotten_area::QualifiedRottenAreaThink),
}
impl QuestSourceAction {
    fn request(&self, fence: &CurrentCharacterGameplayFence) -> Result<QuestTransitionRequest> {
        match self {
            Self::SoulWar(x) => x.request(fence),
            Self::RottenArea(x) => x.request(fence),
        }
    }
    fn binding(&self, character: CharacterId, request: &QuestTransitionRequest) -> [u8; 33] {
        match self {
            Self::SoulWar(x) => x.binding(character, request),
            Self::RottenArea(x) => x.binding(character, request),
        }
    }
}

#[cfg(test)]
#[path = "m07_counter_postgres_tests.rs"]
mod m07_counter_postgres_tests;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::durability) struct TravelSteps {
    pub(in crate::durability) postman: &'static str,
    pub(in crate::durability) stone_quest: &'static str,
    pub(in crate::durability) stone_track: &'static str,
    pub(in crate::durability) stone_enter: &'static str,
    pub(in crate::durability) stone_return: &'static str,
    pub(in crate::durability) passage: &'static str,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub(in crate::durability) static TRAVEL_STEPS: std::sync::LazyLock<TravelSteps> =
    std::sync::LazyLock::new(|| {
        serde_json::from_str(include_str!(
            "../../../../../content/quests/travel-steps.json"
        ))
        .expect("invalid quests/travel-steps.json")
    });

#[test]
fn loads_travel_steps() {
    assert!(
        TRAVEL_STEPS.stone_enter != TRAVEL_STEPS.stone_return
            && TRAVEL_STEPS.postman != TRAVEL_STEPS.stone_quest
    );
}
