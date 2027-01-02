//! Typed, fenced Character Charm commands (CHARM-3, migration 0020).
//!
//! Three commands exist: unlock the next stage of a charm, assign an unlocked charm to a
//! Bestiary race, and remove an assigned charm for its gold fee (migration 0195). Each is one Character transaction under the same current gameplay fence as an
//! XP award (recovery fence, FND-04 session/lease/scope, current scope assignment and node
//! incarnation, the root row-locked at the expected CharacterRevision), validated against the
//! balance derived in that transaction, and advancing the CharacterRevision exactly once. A remove
//! pays `level * 100` gold, or 75% of that with Charm Expansion, through
//! [`burn_fee_in_transaction`] in the same transaction. Charm Points and Minor Charm Echoes are never stored (2a).
//!
//! Bestiary progress (CHARM-2), promotion and the slot entitlement are read through
//! [`CharmFacts`] inside the command's transaction. Earned currency only grows, and every writer
//! of the unlocks takes the same root lock and revision, so a double spend is impossible.

use super::db::pass_locks::PassKeys;
use crate::durability::db::commit_semantic_read;
use super::character_authority::{ReconciledCharacterAuthority, assert_recovery_fence};
use super::character_progression::{
    CharacterProgressionError, CurrentCharacterGameplayFence, assert_gameplay_fence, numeric_u64,
    observe_gameplay_fence, state_matches_root, uuid_text, valid_revision,
};
use super::db::{
    begin_semantic_transaction, begin_type2_transaction, commit_semantic_transaction,
    lock_admission_relations,
};
use super::item_fee_burn::{
    FeeBurnCause, FeeBurnError, FeeBurnOutcome, FeeBurnRequest, FeeChangeFacts,
    burn_fee_in_transaction,
};
use super::runtime_scope_assignment::NodeIncarnationProof;
use super::{DurabilityError, DurabilityRoot};
use crate::domain::bestiary::BestiaryRace;
use crate::domain::charm::{
    BestiaryRaceKey, BestiaryStage, CharmBalance, CharmCatalogue, CharmCategory, CharmKey,
    CharmRuleError, CharmSlotEntitlement, CharmStage, derive_balance, plan_assign, plan_unlock,
};
use crate::domain::{CharacterId, CharacterRevision};
use crate::foundation::RuntimeScopeRefV1;
use sha2::{Digest, Sha256};
use sqlx::Row;
use sqlx::postgres::PgConnection;
use std::collections::BTreeMap;
use std::future::Future;
use std::sync::{Arc, LazyLock};

pub mod echo_warden;

type Result<T> = std::result::Result<T, CharmStateError>;
const COMMAND_BINDING_VERSION: u8 = 1;
const CATALOGUE_DIGEST_VERSION: u8 = 1;
const KIND_UNLOCK: i16 = 1;
const KIND_ASSIGN: i16 = 2;
const KIND_REMOVE: i16 = 3;
const KIND_RESET: i16 = 4;
/// Crystal `iobestiary.cpp` `sendBuyCharmRune` action 2 starts at `level * 100`; Global's
/// Charm Expansion discount is 25%, so its integral result is `level * 75`.
const REMOVE_FEE_GOLD_PER_LEVEL: u64 = 100;
const EXPANDED_REMOVE_FEE_GOLD_PER_LEVEL: u64 = 75;
const CATEGORY_MAJOR: i16 = 1;
const CATEGORY_MINOR: i16 = 2;
const MAX_VIEW_RACES: usize = oteryn_protocol_oteryn::bestiary::MAX_BESTIARY_VIEW_ENTRIES;
const MAX_VIEW_CHARMS: usize = oteryn_protocol_oteryn::charm::MAX_CHARMS;

/// The idempotency identity of one Charm command (UUIDv7), issued once per player command.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CharmCommandOccurrence([u8; 16]);

impl CharmCommandOccurrence {
    pub fn from_bytes(bytes: [u8; 16]) -> Result<Self> {
        if bytes[6] >> 4 != 7 || bytes[8] & 0xc0 != 0x80 {
            return Err(CharmStateError::InvalidInput);
        }
        Ok(Self(bytes))
    }

    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; 16] {
        &self.0
    }
}

/// The Character facts a Charm command depends on and that other slices own. Every method reads
/// within the Charm command's transaction (`connection`), after the Character root is locked.
/// The Bestiary methods must never report less progress than before for the same Character and
/// definition revision: kill counters saturate and never fall (§4.1).
///
/// [`BestiaryCharmFacts`] is the production implementation over the CHARM-2 kill counters.
pub trait CharmFacts: Send + Sync + 'static {
    /// The completed Bestiary stage of `race` for `character` (0 when the race is unknown).
    fn completed_stage<'a>(
        &'a self,
        connection: &'a mut PgConnection,
        character: CharacterId,
        race: &'a BestiaryRaceKey,
    ) -> impl Future<Output = std::result::Result<BestiaryStage, DurabilityError>> + Send + 'a;

    /// The `charm_points` of each of `character`'s completed Bestiary entries.
    fn completed_entry_charm_points<'a>(
        &'a self,
        connection: &'a mut PgConnection,
        character: CharacterId,
    ) -> impl Future<Output = std::result::Result<Vec<u32>, DurabilityError>> + Send + 'a;

    /// Whether `character` is promoted (100 Minor Charm Echoes).
    fn promoted<'a>(
        &'a self,
        connection: &'a mut PgConnection,
        character: CharacterId,
    ) -> impl Future<Output = std::result::Result<bool, DurabilityError>> + Send + 'a;

    /// What bounds `character`'s number of assigned charms at this command.
    fn slot_entitlement<'a>(
        &'a self,
        connection: &'a mut PgConnection,
        character: CharacterId,
    ) -> impl Future<Output = std::result::Result<CharmSlotEntitlement, DurabilityError>> + Send + 'a;
}

/// One Bestiary entry as the Charm rules see it: the race bound from its Creature definition
/// and the entry's `charm_points`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BestiaryCharmEntry {
    pub race: BestiaryRace,
    pub charm_points: u32,
}

/// Production [`CharmFacts`] over the CHARM-2 kill counters (`game_character_bestiary_progress`),
/// read in the Charm command's transaction. Every counter writer advances the CharacterRevision
/// under the same root lock, so the counters read here are current. A counter of a race missing
/// from `entries` earns nothing and admits no assignment. Promotion is read from the durable
/// purchase under the caller's fence. Charm Expansion is the permanent Character entitlement.
#[derive(Debug, Clone)]
pub struct BestiaryCharmFacts {
    entries: Arc<BTreeMap<String, BestiaryCharmEntry>>,
    premium: crate::domain::premium::PremiumGate,
}

impl BestiaryCharmFacts {
    /// The same embedded Bestiary race thresholds and rewards the live Charm command reads.
    pub(super) fn canonical() -> Option<&'static Self> {
        static FACTS: LazyLock<Option<BestiaryCharmFacts>> = LazyLock::new(|| {
            let entries = crate::content::canonical_bestiary_rows(crate::content::ProjectEvidenceLimits {
                max_documents: 6,
                max_document_bytes: 2_500_000,
                max_total_bytes: 8_000_000,
                max_json_depth: 10,
                max_decoded_fields: 65_000,
                max_string_bytes: 1_000_000,
                max_locator_bytes: 128,
                max_locator_segments: 5,
                max_reference_records: 4096,
                max_import_records: 1,
                max_reimport_states: 1,
            })
            .ok()?;
            BestiaryCharmFacts::new(
                entries
                    .into_iter()
                    .map(|(race, charm_points)| BestiaryCharmEntry { race, charm_points }),
            )
            .ok()
        });
        FACTS.as_ref()
    }

    pub(super) fn entries(&self) -> &BTreeMap<String, BestiaryCharmEntry> {
        &self.entries
    }

    /// The admitted session's current-only Premium gate. Expansion remains character-owned.
    pub fn with_premium_gate(mut self, premium: crate::domain::premium::PremiumGate) -> Self {
        self.premium = premium;
        self
    }

    /// Rejects a duplicate race and a race key that is not a Bestiary race key.
    pub fn new(entries: impl IntoIterator<Item = BestiaryCharmEntry>) -> Result<Self> {
        let mut map = BTreeMap::new();
        for entry in entries {
            let key = BestiaryRaceKey::new(entry.race.key())
                .map_err(|_| CharmStateError::InvalidInput)?;
            if map.insert(key.as_str().to_owned(), entry).is_some() {
                return Err(CharmStateError::InvalidInput);
            }
            if map.len() > MAX_VIEW_RACES {
                return Err(CharmStateError::InvalidInput);
            }
        }
        Ok(Self {
            entries: Arc::new(map),
            premium: crate::domain::premium::PremiumGate::CLOSED,
        })
    }
}

pub use oteryn_gameplay_progression::bestiary::bestiary_stage;

impl CharmFacts for BestiaryCharmFacts {
    async fn completed_stage(
        &self,
        connection: &mut PgConnection,
        character: CharacterId,
        race: &BestiaryRaceKey,
    ) -> std::result::Result<BestiaryStage, DurabilityError> {
        let Some(entry) = self.entries.get(race.as_str()) else {
            return Ok(BestiaryStage::NONE);
        };
        let kill_count: Option<i64> = sqlx::query_scalar(
            "SELECT kill_count FROM game_character_bestiary_progress \
              WHERE character_id = encode($1,'hex')::uuid AND race_key = $2",
        )
        .bind(character.as_bytes().as_slice())
        .bind(race.as_str())
        .fetch_optional(&mut *connection)
        .await?;
        let kill_count = u32::try_from(kill_count.unwrap_or(0))
            .map_err(|_| DurabilityError::InvalidStoredState)?;
        Ok(bestiary_stage(&entry.race, kill_count))
    }

    async fn completed_entry_charm_points(
        &self,
        connection: &mut PgConnection,
        character: CharacterId,
    ) -> std::result::Result<Vec<u32>, DurabilityError> {
        let keys: Vec<_> = self.entries.keys().cloned().collect();
        let rows = sqlx::query(
            "SELECT wanted.race_key, p.kill_count FROM unnest($2::text[]) wanted(race_key) \
               JOIN LATERAL (SELECT kill_count FROM game_character_bestiary_progress \
                  WHERE character_id = encode($1,'hex')::uuid AND race_key = wanted.race_key \
                  LIMIT 1) p ON true ORDER BY wanted.race_key",
        )
        .bind(character.as_bytes().as_slice())
        .bind(&keys)
        .fetch_all(&mut *connection)
        .await?;
        let mut points = Vec::new();
        for row in rows {
            let race_key: String = row.try_get("race_key")?;
            let kill_count = u32::try_from(row.try_get::<i64, _>("kill_count")?)
                .map_err(|_| DurabilityError::InvalidStoredState)?;
            if let Some(entry) = self.entries.get(&race_key)
                && entry.race.is_complete(kill_count)
            {
                points.push(entry.charm_points);
            }
        }
        Ok(points)
    }

    async fn promoted(
        &self,
        connection: &mut PgConnection,
        character: CharacterId,
    ) -> std::result::Result<bool, DurabilityError> {
        super::character_promotion::read_durable_promotion(connection, character).await
    }

    async fn slot_entitlement(
        &self,
        connection: &mut PgConnection,
        character: CharacterId,
    ) -> std::result::Result<CharmSlotEntitlement, DurabilityError> {
        let expanded: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM game_character_charm_expansions \
              WHERE character_id = encode($1,'hex')::uuid)",
        )
        .bind(character.as_bytes().as_slice())
        .fetch_one(connection)
        .await?;
        Ok(if expanded {
            CharmSlotEntitlement::CharmExpansion
        } else if self.premium.premium_current() {
            // Crystal src/io/iobestiary.cpp:603-607: Premium without Expansion has six slots.
            CharmSlotEntitlement::Premium
        } else {
            CharmSlotEntitlement::Free
        })
    }
}

fn removal_fee_gold(level: u64, entitlement: CharmSlotEntitlement) -> Option<u64> {
    let per_level = if entitlement == CharmSlotEntitlement::CharmExpansion {
        EXPANDED_REMOVE_FEE_GOLD_PER_LEVEL
    } else {
        REMOVE_FEE_GOLD_PER_LEVEL
    };
    level.checked_mul(per_level)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CharmCommand {
    ResetAll {
        charm: CharmKey,
        fee: Box<CharmRemoveFee>,
    },
    UnlockNextStage {
        charm: CharmKey,
    },
    Assign {
        charm: CharmKey,
        race: BestiaryRaceKey,
    },
    /// Free the charm's race for `level * 100` gold.
    Remove {
        charm: CharmKey,
        fee: Box<CharmRemoveFee>,
    },
}

impl CharmCommand {
    #[must_use]
    pub const fn charm(&self) -> &CharmKey {
        match self {
            Self::UnlockNextStage { charm }
            | Self::Assign { charm, .. }
            | Self::Remove { charm, .. }
            | Self::ResetAll { charm, .. } => charm,
        }
    }
}

/// The fee burn's identities and coin facts, fixed before the first attempt and reused on every
/// retry. They are retry-local: the command binding covers only the charm.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CharmRemoveFee {
    pub transaction_id: [u8; 16],
    pub event_id: [u8; 16],
    pub occurred_at_unix_ms: i64,
    pub change: FeeChangeFacts,
}

/// One Charm command. `catalogue` is the static charm catalogue of content revision
/// `catalogue_revision`, which must be the Character root's current content revision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CharmCommandRequest {
    pub occurrence: CharmCommandOccurrence,
    pub command: CharmCommand,
    pub catalogue_revision: String,
    pub catalogue: CharmCatalogue,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CharmCommandEffect {
    Reset {
        fee_gold_units: u64,
    },
    Unlocked {
        /// 0 when the charm was locked.
        stage_before: u8,
        stage_after: CharmStage,
        cost: u32,
    },
    Assigned {
        race: BestiaryRaceKey,
    },
    Removed {
        race: BestiaryRaceKey,
        fee_gold_units: u64,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommittedCharmCommand {
    pub occurrence: CharmCommandOccurrence,
    pub character_id: CharacterId,
    pub original_character_revision: CharacterRevision,
    pub committed_character_revision: CharacterRevision,
    pub charm: CharmKey,
    pub category: CharmCategory,
    pub effect: CharmCommandEffect,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CharmCommandOutcome {
    Committed(CommittedCharmCommand),
    AlreadyCommitted(CommittedCharmCommand),
}

/// The stored Charm state of one Character. The balance is derived from it with
/// [`derive_balance`] and the Character's [`CharmFacts`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CharacterCharmState {
    pub unlocks: BTreeMap<CharmKey, CharmStage>,
    pub assignments: BTreeMap<CharmKey, BestiaryRaceKey>,
}

/// A character-bound CHARM-4 view built from the CHARM-3 durable snapshot. Keeping the character
/// beside the snapshot prevents a state loaded for one session from being evaluated for another.
#[derive(Debug, Clone)]
pub struct CombatCharmState {
    character: CharacterId,
    state: CharacterCharmState,
}

impl CombatCharmState {
    #[must_use]
    pub const fn new(character: CharacterId, state: CharacterCharmState) -> Self {
        Self { character, state }
    }
}

impl oteryn_gameplay_progression::charm_effects::CharmStateRead for CombatCharmState {
    fn character(&self) -> [u8; 16] {
        *self.character.as_bytes()
    }

    fn assignments_for_race(
        &self,
        race_key: &str,
    ) -> std::result::Result<
        Vec<oteryn_gameplay_progression::charm_effects::CharmAssignment>,
        oteryn_gameplay_progression::charm_effects::CharmStateUnavailable,
    > {
        Ok(self
            .state
            .assignments
            .iter()
            .filter(|(_, race)| race.as_str() == race_key)
            .filter_map(|(charm, _)| {
                self.state.unlocks.get(charm).map(|stage| {
                    oteryn_gameplay_progression::charm_effects::CharmAssignment {
                        charm_key: charm.as_str().to_owned(),
                        unlocked_stage: stage.get(),
                    }
                })
            })
            .collect())
    }
}

/// The admitted content generation's bounded keys and progression catalogue.
#[allow(
    dead_code,
    reason = "standalone durability suites path-load these production types without Charm cases"
)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CharmProgressionReadRequest {
    pub catalogue_revision: String,
    pub catalogue: CharmCatalogue,
    pub races: Vec<BestiaryRaceKey>,
}

/// Both views' durable inputs, read together under one current gameplay fence and root lock.
#[allow(
    dead_code,
    reason = "standalone durability suites path-load these production types without Charm cases"
)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CharacterCharmProgressionSnapshot {
    pub first_reset_free: bool,
    pub character_revision: CharacterRevision,
    pub state: CharacterCharmState,
    /// Only races of the admitted generation. Historical counters remain in storage.
    pub bestiary_counts: BTreeMap<BestiaryRaceKey, u32>,
    pub balance: CharmBalance,
    pub slot_entitlement: CharmSlotEntitlement,
}

#[derive(Debug)]
pub enum CharmStateError {
    InvalidInput,
    AuthorityRejected,
    MissingProgressionState,
    CharacterRevisionMismatch,
    CharmContextMismatch,
    ConflictingOccurrence,
    Rule(CharmRuleError),
    /// A remove names an unassigned charm, or a reset has no unlocks or assignments.
    NotAssigned,
    /// The coins and the bank cannot pay the remove fee.
    InsufficientGold,
    /// The fee's change cannot be placed in the backpack.
    FeeChangeDoesNotFit,
    Unavailable(DurabilityError),
}

impl From<DurabilityError> for CharmStateError {
    fn from(error: DurabilityError) -> Self {
        Self::Unavailable(error)
    }
}

impl std::fmt::Display for CharmStateError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidInput => formatter.write_str("invalid Charm command input"),
            Self::AuthorityRejected => formatter.write_str("Charm command authority rejected"),
            Self::MissingProgressionState => {
                formatter.write_str("Character progression state is missing")
            }
            Self::CharacterRevisionMismatch => {
                formatter.write_str("Character revision does not match")
            }
            Self::CharmContextMismatch => {
                formatter.write_str("Charm catalogue or Character context does not match")
            }
            Self::ConflictingOccurrence => {
                formatter.write_str("Charm command occurrence was reused with different semantics")
            }
            Self::Rule(error) => write!(formatter, "Charm rule rejected the command: {error:?}"),
            Self::NotAssigned => formatter.write_str("Charm is not assigned"),
            Self::InsufficientGold => formatter.write_str("not enough gold for the Charm fee"),
            Self::FeeChangeDoesNotFit => {
                formatter.write_str("Charm fee change does not fit the backpack")
            }
            Self::Unavailable(error) => {
                write!(formatter, "Charm storage is unavailable: {error:?}")
            }
        }
    }
}

impl std::error::Error for CharmStateError {}

impl DurabilityRoot {
    /// Read Bestiary counters, charms, balances and entitlement at the same CharacterRevision.
    /// The revision supplied by the caller is expected evidence; all live authority is checked
    /// by the existing gameplay fence. Current-generation key probes bound historical reads.
    #[allow(
        dead_code,
        reason = "standalone durability suites path-load these production types without Charm cases"
    )]
    pub async fn read_character_charm_progression<F: CharmFacts>(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
        mut request: CharmProgressionReadRequest,
        facts: F,
    ) -> Result<CharacterCharmProgressionSnapshot> {
        check_view_request(&mut request)?;
        let recovery = authority
            .record_for(self)
            .map_err(|_| CharmStateError::AuthorityRejected)?;
        let node = node.clone();
        self.run_look_in_turn(recovery, move |tx| {
                Box::pin(async move {
                    let root = match observe_gameplay_fence(tx, &fence, &node).await? {
                        Ok(root) => root,
                        Err(error) => return Ok(Err(fence_error(error))),
                    };
                    let row = sqlx::query(
                        "SELECT character_revision::text, profile_revision, ruleset_revision, \
                                content_revision FROM game_character_progression_state \
                          WHERE character_id = encode($1,'hex')::uuid",
                    )
                    .bind(fence.character_id.as_bytes().as_slice())
                    .fetch_optional(&mut **tx)
                    .await?;
                    let Some(row) = row else {
                        return Ok(Err(CharmStateError::MissingProgressionState));
                    };
                    if numeric_u64(&row, "character_revision")? != root.revision {
                        return Err(DurabilityError::InvalidStoredState);
                    }
                    if !state_matches_root(&row, &root)
                        || row.try_get::<String, _>("content_revision")?
                            != request.catalogue_revision
                    {
                        return Ok(Err(CharmStateError::CharmContextMismatch));
                    }
                    let result = load_progression_snapshot(
                        tx,
                        fence.character_id,
                        fence.expected_character_revision,
                        &request,
                        &facts,
                    )
                    .await?;
                    Ok(Ok(result))
                })
            })
            .await?
    }

    /// Read the receipt of a command whose session lost control, and the Charm view after it.
    /// The admission lock serializes this read with the original writer, so an absent receipt
    /// proves that nothing was written. It never reacquires gameplay authority.
    #[allow(
        dead_code,
        reason = "standalone durability suites path-load these production types without Charm cases"
    )]
    pub async fn recover_charm_command<F: CharmFacts>(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        character_id: CharacterId,
        occurrence: CharmCommandOccurrence,
        mut request: CharmProgressionReadRequest,
        facts: F,
    ) -> Result<Option<(CommittedCharmCommand, CharacterCharmProgressionSnapshot)>> {
        check_view_request(&mut request)?;
        let recovery = authority
            .record_for(self)
            .map_err(|_| CharmStateError::AuthorityRejected)?;
        self.issue_owned_pass_in_turn(PassKeys::of_character(character_id))
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    lock_admission_relations(&mut tx).await?;
                    let receipt = load_receipt(&mut tx, occurrence)
                        .await?
                        .as_ref()
                        .map(decode_receipt)
                        .transpose()?;
                    let Some(receipt) = receipt else {
                        commit_semantic_read(tx, deadline).await?;
                        return Ok(Ok(None));
                    };
                    if receipt.character_id != character_id {
                        return Err(DurabilityError::InvalidStoredState);
                    }
                    let row = sqlx::query(
                        "SELECT character_revision::text, content_revision \
                           FROM game_character_progression_state \
                          WHERE character_id = encode($1,'hex')::uuid",
                    )
                    .bind(character_id.as_bytes().as_slice())
                    .fetch_optional(&mut *tx)
                    .await?;
                    let Some(row) = row else {
                        return Ok(Err(CharmStateError::MissingProgressionState));
                    };
                    if row.try_get::<String, _>("content_revision")? != request.catalogue_revision {
                        return Ok(Err(CharmStateError::CharmContextMismatch));
                    }
                    let revision = CharacterRevision::new(numeric_u64(&row, "character_revision")?)
                        .map_err(|_| DurabilityError::InvalidStoredState)?;
                    let snapshot = load_progression_snapshot(
                        &mut tx,
                        character_id,
                        revision,
                        &request,
                        &facts,
                    )
                    .await?;
                    commit_semantic_read(tx, deadline).await?;
                    Ok(Ok(Some((receipt, snapshot))))
                })
            })
            .await?
    }

    /// Commit one Charm command. Exact occurrence replay returns its retained result without
    /// reacquiring session authority; changed semantic reuse conflicts. A new occurrence is
    /// fenced like an XP award and validated against the stored unlocks and assignments and the
    /// earning facts, all read after the Character root is locked in the same transaction.
    /// Runtime callers reach it only through a
    /// [`RevisionSlot`](super::character_revision_sequencer::RevisionSlot) (CHAR-REV-SEQ-1).
    pub async fn commit_charm_command<F: CharmFacts>(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
        request: CharmCommandRequest,
        facts: F,
    ) -> Result<CharmCommandOutcome> {
        validate_request(&fence, &request)?;
        let digest = catalogue_digest(&request.catalogue)?;
        let binding = command_binding(&fence, &request, &digest)?;
        let recovery = authority
            .record_for(self)
            .map_err(|_| CharmStateError::AuthorityRejected)?;
        let node = node.clone();

        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_type2_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    lock_admission_relations(&mut tx).await?;

                    sqlx::query(
                        "SELECT pg_advisory_xact_lock(hashtextextended(\
                         'oteryn:character-charm:' || encode($1, 'hex'), 0))",
                    )
                    .bind(request.occurrence.0.as_slice())
                    .execute(&mut **tx)
                    .await?;

                    if let Some(row) = load_receipt(&mut tx, request.occurrence).await? {
                        let stored: Vec<u8> = row.try_get("command_binding")?;
                        if stored != binding {
                            return Ok(Err(CharmStateError::ConflictingOccurrence));
                        }
                        let committed = decode_receipt(&row)?;
                        tx.commit(deadline).await?;
                        return Ok(Ok(CharmCommandOutcome::AlreadyCommitted(committed)));
                    }

                    // The XP writer's own fence, so every Character write is fenced identically.
                    let root = match assert_gameplay_fence(&mut tx, &fence, &node).await? {
                        Ok(root) => root,
                        Err(error) => return Ok(Err(fence_error(error))),
                    };

                    let state = sqlx::query(
                        "SELECT character_revision::text, level, total_experience, \
                                profile_revision, ruleset_revision, content_revision, \
                                simulation_revision, evidence_revision, declaration_revision, \
                                policy_revision, reward_revision \
                           FROM game_character_progression_state \
                          WHERE character_id = encode($1,'hex')::uuid FOR UPDATE",
                    )
                    .bind(fence.character_id.as_bytes().as_slice())
                    .fetch_optional(&mut **tx)
                    .await?;
                    let Some(state) = state else {
                        return Ok(Err(CharmStateError::MissingProgressionState));
                    };
                    if numeric_u64(&state, "character_revision")? != root.revision {
                        return Err(DurabilityError::InvalidStoredState);
                    }
                    // The state's content revision equals the fenced root's, so the catalogue
                    // must belong to the Character's current content.
                    if !state_matches_root(&state, &root)
                        || state.try_get::<String, _>("content_revision")?
                            != request.catalogue_revision
                    {
                        return Ok(Err(CharmStateError::CharmContextMismatch));
                    }

                    let current = load_charm_state(&mut tx, fence.character_id).await?;
                    let effect = match &request.command {
                        CharmCommand::UnlockNextStage { charm } => {
                            let mut points = facts
                                .completed_entry_charm_points(&mut tx, fence.character_id)
                                .await?;
                            points.extend(echo_warden::earned_points(&mut tx, fence.character_id).await?);
                            let promoted = facts.promoted(&mut tx, fence.character_id).await?;
                            let planned = derive_balance(
                                &request.catalogue,
                                &current.unlocks,
                                points,
                                promoted,
                            )
                            .and_then(|balance| {
                                plan_unlock(&request.catalogue, &current.unlocks, &balance, charm)
                            });
                            match planned {
                                Ok(plan) => (
                                    plan.category,
                                    CharmCommandEffect::Unlocked {
                                        stage_before: plan.stage_before,
                                        stage_after: plan.stage_after,
                                        cost: plan.cost,
                                    },
                                ),
                                Err(error) => return Ok(Err(CharmStateError::Rule(error))),
                            }
                        }
                        CharmCommand::Assign { charm, race } => {
                            let stage = facts
                                .completed_stage(&mut tx, fence.character_id, race)
                                .await?;
                            let entitlement =
                                facts.slot_entitlement(&mut tx, fence.character_id).await?;
                            match plan_assign(
                                &request.catalogue,
                                &current.unlocks,
                                &current.assignments,
                                charm,
                                race,
                                stage,
                                entitlement,
                            ) {
                                Ok(plan) => (
                                    plan.category,
                                    CharmCommandEffect::Assigned { race: plan.race },
                                ),
                                Err(error) => return Ok(Err(CharmStateError::Rule(error))),
                            }
                        }
                        CharmCommand::ResetAll { .. } => {
                            if current.unlocks.is_empty() && current.assignments.is_empty() {
                                return Ok(Err(CharmStateError::NotAssigned));
                            }
                            let level = u64::try_from(state.try_get::<i64, _>("level")?)
                                .map_err(|_| DurabilityError::InvalidStoredState)?;
                            let entitlement = facts.slot_entitlement(&mut tx, fence.character_id).await?;
                            let fee_gold_units = if first_reset_free(&mut tx, fence.character_id).await? {
                                0
                            } else {
                                crate::domain::charm::reset_all_fee(level, entitlement)
                                    .ok_or(DurabilityError::InvalidStoredState)?
                            };
                            (CharmCategory::Major, CharmCommandEffect::Reset { fee_gold_units })
                        }
                        CharmCommand::Remove { charm, .. } => {
                            let category = match request.catalogue.get(charm) {
                                Ok(definition) => definition.category,
                                Err(error) => return Ok(Err(CharmStateError::Rule(error))),
                            };
                            let Some(race) = current.assignments.get(charm) else {
                                return Ok(Err(CharmStateError::NotAssigned));
                            };
                            let level = u64::try_from(state.try_get::<i64, _>("level")?)
                                .map_err(|_| DurabilityError::InvalidStoredState)?;
                            let entitlement = facts
                                .slot_entitlement(&mut tx, fence.character_id)
                                .await?;
                            let fee_gold_units = removal_fee_gold(level, entitlement)
                                .ok_or(DurabilityError::InvalidStoredState)?;
                            (
                                category,
                                CharmCommandEffect::Removed {
                                    race: race.clone(),
                                    fee_gold_units,
                                },
                            )
                        }
                    };
                    let (category, effect) = effect;

                    let committed_revision = root
                        .revision
                        .checked_add(1)
                        .ok_or(DurabilityError::InvalidStoredState)?;
                    let root_update = sqlx::query(
                        "UPDATE game_character_roots SET character_revision = $2::text::numeric(20,0) \
                          WHERE character_id = encode($1,'hex')::uuid \
                            AND character_revision = $3::text::numeric(20,0)",
                    )
                    .bind(fence.character_id.as_bytes().as_slice())
                    .bind(committed_revision.to_string())
                    .bind(root.revision.to_string())
                    .execute(&mut **tx)
                    .await?;
                    if root_update.rows_affected() != 1 {
                        return Err(DurabilityError::InvalidStoredState);
                    }
                    let state_update = sqlx::query(
                        "UPDATE game_character_progression_state \
                            SET character_revision = $2::text::numeric(20,0) \
                          WHERE character_id = encode($1,'hex')::uuid \
                            AND character_revision = $3::text::numeric(20,0)",
                    )
                    .bind(fence.character_id.as_bytes().as_slice())
                    .bind(committed_revision.to_string())
                    .bind(root.revision.to_string())
                    .execute(&mut **tx)
                    .await?;
                    if state_update.rows_affected() != 1 {
                        return Err(DurabilityError::InvalidStoredState);
                    }

                    let (kind, stage_before, stage_after, cost, race, fee_gold) = match &effect {
                        CharmCommandEffect::Reset { fee_gold_units } => (
                            KIND_RESET, None, None, None, None,
                            Some(i64::try_from(*fee_gold_units).map_err(|_| DurabilityError::InvalidStoredState)?),
                        ),
                        CharmCommandEffect::Unlocked {
                            stage_before,
                            stage_after,
                            cost,
                        } => (
                            KIND_UNLOCK,
                            Some(i16::from(*stage_before)),
                            Some(i16::from(stage_after.get())),
                            Some(i64::from(*cost)),
                            None,
                            None,
                        ),
                        CharmCommandEffect::Assigned { race } => {
                            (KIND_ASSIGN, None, None, None, Some(race.as_str()), None)
                        }
                        CharmCommandEffect::Removed {
                            race,
                            fee_gold_units,
                        } => (
                            KIND_REMOVE,
                            None,
                            None,
                            None,
                            Some(race.as_str()),
                            Some(
                                i64::try_from(*fee_gold_units)
                                    .map_err(|_| DurabilityError::InvalidStoredState)?,
                            ),
                        ),
                    };
                    let fee_transaction = match &request.command {
                        CharmCommand::Remove { fee, .. } | CharmCommand::ResetAll { fee, .. } if fee_gold != Some(0) => Some(fee.transaction_id),
                        _ => None,
                    };
                    let charm = request.command.charm();
                    let receipt = sqlx::query(
                        "INSERT INTO game_character_charm_receipts(\
                           charm_occurrence_id, command_binding, catalogue_digest, \
                           catalogue_revision, character_id, original_character_revision, \
                           committed_character_revision, level_before, level_after, \
                           experience_before, experience_after, command_kind, charm_key, \
                           charm_category, stage_before, stage_after, stage_cost, race_key, \
                           profile_revision, ruleset_revision, content_revision, \
                           simulation_revision, evidence_revision, declaration_revision, \
                           policy_revision, reward_revision, committed_at, \
                           assignment_ordinal, fee_transaction_id, fee_gold_units) \
                         SELECT encode($1,'hex')::uuid, $2, $3, $4, s.character_id, \
                           $5::text::numeric(20,0), $6::text::numeric(20,0), s.level, s.level, \
                           s.total_experience, s.total_experience, $7, $8, $9, $10, $11, $12, \
                           $13, s.profile_revision, s.ruleset_revision, s.content_revision, \
                           s.simulation_revision, s.evidence_revision, s.declaration_revision, \
                           s.policy_revision, s.reward_revision, \
                           floor(extract(epoch FROM statement_timestamp())*1000)::bigint, \
                           CASE WHEN $7 = 1 THEN 1 ELSE (\
                             SELECT count(*) + 1 FROM game_character_charm_receipts p \
                              WHERE p.character_id = s.character_id AND p.charm_key = $8 \
                                AND p.command_kind = $7
                                AND p.committed_character_revision > COALESCE((SELECT max(z.committed_character_revision)
                                FROM game_character_charm_receipts z WHERE z.character_id=s.character_id AND z.command_kind=4),0)) END, \
                           CASE WHEN $15::bytea IS NULL THEN NULL \
                                ELSE encode($15,'hex')::uuid END, $16 \
                           FROM game_character_progression_state s \
                          WHERE s.character_id = encode($14,'hex')::uuid",
                    )
                    .bind(request.occurrence.0.as_slice())
                    .bind(&binding)
                    .bind(digest.as_slice())
                    .bind(&request.catalogue_revision)
                    .bind(root.revision.to_string())
                    .bind(committed_revision.to_string())
                    .bind(kind)
                    .bind(charm.as_str())
                    .bind(category_code(category))
                    .bind(stage_before)
                    .bind(stage_after)
                    .bind(cost)
                    .bind(race)
                    .bind(fence.character_id.as_bytes().as_slice())
                    .bind(fee_transaction.as_ref().map(<[u8; 16]>::as_slice))
                    .bind(fee_gold)
                    .execute(&mut **tx)
                    .await?;
                    if receipt.rows_affected() != 1 {
                        return Err(DurabilityError::InvalidStoredState);
                    }

                    match &effect {
                        CharmCommandEffect::Unlocked { stage_after, .. } => {
                            sqlx::query(
                                "INSERT INTO game_character_charm_unlocks(\
                                   character_id, charm_key, unlocked_stage, \
                                   committed_character_revision, last_charm_occurrence_id) \
                                 VALUES (encode($1,'hex')::uuid, $2, $3, \
                                   $4::text::numeric(20,0), encode($5,'hex')::uuid) \
                                 ON CONFLICT (character_id, charm_key) DO UPDATE \
                                   SET unlocked_stage = EXCLUDED.unlocked_stage, \
                                       committed_character_revision = \
                                         EXCLUDED.committed_character_revision, \
                                       last_charm_occurrence_id = \
                                         EXCLUDED.last_charm_occurrence_id",
                            )
                            .bind(fence.character_id.as_bytes().as_slice())
                            .bind(charm.as_str())
                            .bind(i16::from(stage_after.get()))
                            .bind(committed_revision.to_string())
                            .bind(request.occurrence.0.as_slice())
                            .execute(&mut **tx)
                            .await?;
                        }
                        CharmCommandEffect::Assigned { race } => {
                            sqlx::query(
                                "INSERT INTO game_character_charm_assignments(\
                                   character_id, charm_key, race_key, charm_category, \
                                   committed_character_revision, charm_occurrence_id) \
                                 VALUES (encode($1,'hex')::uuid, $2, $3, $4, \
                                   $5::text::numeric(20,0), encode($6,'hex')::uuid)",
                            )
                            .bind(fence.character_id.as_bytes().as_slice())
                            .bind(charm.as_str())
                            .bind(race.as_str())
                            .bind(category_code(category))
                            .bind(committed_revision.to_string())
                            .bind(request.occurrence.0.as_slice())
                            .execute(&mut **tx)
                            .await?;
                        }
                        CharmCommandEffect::Reset { fee_gold_units }
                        | CharmCommandEffect::Removed { fee_gold_units, .. } => {
                            let reset = matches!(effect, CharmCommandEffect::Reset { .. });
                            let deleted = sqlx::query(
                                "DELETE FROM game_character_charm_assignments \
                                  WHERE character_id = encode($1,'hex')::uuid AND ($3 OR charm_key = $2)",
                            )
                            .bind(fence.character_id.as_bytes().as_slice())
                            .bind(charm.as_str())
                            .bind(reset)
                            .execute(&mut **tx)
                            .await?;
                            if !reset && deleted.rows_affected() != 1 {
                                return Err(DurabilityError::InvalidStoredState);
                            }
                            if reset {
                                sqlx::query("DELETE FROM game_character_charm_unlocks WHERE character_id=encode($1,'hex')::uuid")
                                    .bind(fence.character_id.as_bytes().as_slice()).execute(&mut **tx).await?;
                            }
                            if *fee_gold_units > 0 {
                                let (CharmCommand::Remove { fee, .. } | CharmCommand::ResetAll { fee, .. }) = &request.command else {
                                    return Err(DurabilityError::InvalidStoredState);
                                };
                                let burn = FeeBurnRequest {
                                    cause: FeeBurnCause::CharmUnassign {
                                        charm: charm.clone(),
                                        occurrence: request.occurrence,
                                    },
                                    fee_gold_units: *fee_gold_units,
                                    transaction_id: fee.transaction_id,
                                    event_id: fee.event_id,
                                    occurred_at_unix_ms: fee.occurred_at_unix_ms,
                                    server_build_id: crate::durability::character_authority::SERVER_BUILD_ID.into(),
                                    change: fee.change.clone(),
                                };
                                match burn_fee_in_transaction(&mut tx, &fence, &burn).await {
                                    Ok(FeeBurnOutcome::Burned(_)) => (),
                                    // A new occurrence's fresh fee transaction cannot be retained.
                                    Ok(FeeBurnOutcome::AlreadyBurned(_)) => {
                                        return Err(DurabilityError::InvalidStoredState);
                                    }
                                    Err(FeeBurnError::InsufficientFunds) => {
                                        return Ok(Err(CharmStateError::InsufficientGold));
                                    }
                                    Err(
                                        FeeBurnError::ChangeDoesNotFit
                                        | FeeBurnError::CapacityExceeded,
                                    ) => return Ok(Err(CharmStateError::FeeChangeDoesNotFit)),
                                    Err(FeeBurnError::Unavailable(error)) => return Err(error),
                                    Err(
                                        FeeBurnError::InvalidInput
                                        | FeeBurnError::CharacterMismatch
                                        | FeeBurnError::ConflictingOccurrence,
                                    ) => return Ok(Err(CharmStateError::InvalidInput)),
                                }
                            }
                        }
                    }

                    let committed = CommittedCharmCommand {
                        occurrence: request.occurrence,
                        character_id: fence.character_id,
                        original_character_revision: fence.expected_character_revision,
                        committed_character_revision: CharacterRevision::new(committed_revision)
                            .map_err(|_| DurabilityError::InvalidStoredState)?,
                        charm: charm.clone(),
                        category,
                        effect,
                    };
                    tx.commit(deadline).await?;
                    Ok(Ok(CharmCommandOutcome::Committed(committed)))
                })
            })
            .await?
    }

    /// Read a retained outcome after a lost response. This proves only what committed for the
    /// occurrence and never reacquires gameplay authority.
    pub async fn reconcile_charm_command(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        occurrence: CharmCommandOccurrence,
    ) -> Result<Option<CommittedCharmCommand>> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| CharmStateError::AuthorityRejected)?;
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    let record = load_receipt(&mut tx, occurrence)
                        .await?
                        .as_ref()
                        .map(decode_receipt)
                        .transpose()?;
                    commit_semantic_read(tx, deadline).await?;
                    Ok(Ok(record))
                })
            })
            .await?
    }

    /// The stored unlocks and assignments of one Character.
    pub async fn read_character_charm_state(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        character_id: CharacterId,
    ) -> Result<CharacterCharmState> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| CharmStateError::AuthorityRejected)?;
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    let state = load_charm_state(&mut tx, character_id).await?;
                    commit_semantic_read(tx, deadline).await?;
                    Ok(Ok(state))
                })
            })
            .await?
    }
}

/// The shared fence refuses with `AuthorityRejected`, `CharacterRevisionMismatch` or
/// `ProgressionContextMismatch`; any other refusal it might add later still fails closed as an
/// authority rejection.
fn fence_error(error: CharacterProgressionError) -> CharmStateError {
    match error {
        CharacterProgressionError::CharacterRevisionMismatch => {
            CharmStateError::CharacterRevisionMismatch
        }
        CharacterProgressionError::ProgressionContextMismatch => {
            CharmStateError::CharmContextMismatch
        }
        CharacterProgressionError::Unavailable(error) => CharmStateError::Unavailable(error),
        _ => CharmStateError::AuthorityRejected,
    }
}

fn validate_request(
    fence: &CurrentCharacterGameplayFence,
    request: &CharmCommandRequest,
) -> Result<()> {
    if fence.character_lease_generation == 0
        || !valid_revision(&request.catalogue_revision)
        || !matches!(fence.runtime_scope, RuntimeScopeRefV1::Channel { .. })
    {
        return Err(CharmStateError::InvalidInput);
    }
    Ok(())
}

const fn category_code(category: CharmCategory) -> i16 {
    match category {
        CharmCategory::Major => CATEGORY_MAJOR,
        CharmCategory::Minor => CATEGORY_MINOR,
    }
}

fn push_text(encoded: &mut Vec<u8>, value: &str) -> Result<()> {
    let length = u16::try_from(value.len()).map_err(|_| CharmStateError::InvalidInput)?;
    encoded.extend_from_slice(&length.to_be_bytes());
    encoded.extend_from_slice(value.as_bytes());
    Ok(())
}

/// Every definition in key order: key, category and the three stage costs.
fn catalogue_digest(catalogue: &CharmCatalogue) -> Result<[u8; 32]> {
    let mut encoded = vec![CATALOGUE_DIGEST_VERSION];
    for definition in catalogue.definitions() {
        push_text(&mut encoded, definition.key.as_str())?;
        encoded.extend_from_slice(&category_code(definition.category).to_be_bytes());
        for cost in definition.stage_costs {
            encoded.extend_from_slice(&cost.to_be_bytes());
        }
    }
    Ok(Sha256::digest(encoded).into())
}

/// The semantic identity of a command. Retry-local authority (session, connection, lease and
/// scope generations) is excluded so a reconnected replay of the same command matches.
fn command_binding(
    fence: &CurrentCharacterGameplayFence,
    request: &CharmCommandRequest,
    catalogue_digest: &[u8; 32],
) -> Result<Vec<u8>> {
    let mut semantic = vec![COMMAND_BINDING_VERSION];
    semantic.extend_from_slice(&request.occurrence.0);
    semantic.extend_from_slice(fence.character_id.as_bytes());
    semantic.extend_from_slice(&fence.expected_character_revision.get().to_be_bytes());
    match &request.command {
        CharmCommand::UnlockNextStage { charm } => {
            semantic.extend_from_slice(&KIND_UNLOCK.to_be_bytes());
            push_text(&mut semantic, charm.as_str())?;
        }
        CharmCommand::Assign { charm, race } => {
            semantic.extend_from_slice(&KIND_ASSIGN.to_be_bytes());
            push_text(&mut semantic, charm.as_str())?;
            push_text(&mut semantic, race.as_str())?;
        }
        CharmCommand::ResetAll { charm, .. } => {
            semantic.extend_from_slice(&KIND_RESET.to_be_bytes());
            push_text(&mut semantic, charm.as_str())?;
        }
        CharmCommand::Remove { charm, .. } => {
            semantic.extend_from_slice(&KIND_REMOVE.to_be_bytes());
            push_text(&mut semantic, charm.as_str())?;
        }
    }
    push_text(&mut semantic, &request.catalogue_revision)?;
    semantic.extend_from_slice(catalogue_digest);
    let digest: [u8; 32] = Sha256::digest(&semantic).into();
    let mut binding = Vec::with_capacity(33);
    binding.push(COMMAND_BINDING_VERSION);
    binding.extend_from_slice(&digest);
    Ok(binding)
}

async fn load_receipt(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    occurrence: CharmCommandOccurrence,
) -> std::result::Result<Option<sqlx::postgres::PgRow>, DurabilityError> {
    Ok(sqlx::query(
        "SELECT charm_occurrence_id::text, command_binding, character_id::text, \
                original_character_revision::text, committed_character_revision::text, \
                command_kind, charm_key, charm_category, stage_before, stage_after, \
                stage_cost, race_key, fee_gold_units \
           FROM game_character_charm_receipts \
          WHERE charm_occurrence_id = encode($1,'hex')::uuid",
    )
    .bind(occurrence.0.as_slice())
    .fetch_optional(&mut **tx)
    .await?)
}

fn decode_receipt(
    row: &sqlx::postgres::PgRow,
) -> std::result::Result<CommittedCharmCommand, DurabilityError> {
    let invalid = |_| DurabilityError::InvalidStoredState;
    let occurrence = CharmCommandOccurrence(uuid_text(row.try_get("charm_occurrence_id")?)?);
    let character =
        CharacterId::from_bytes(uuid_text(row.try_get("character_id")?)?).map_err(invalid)?;
    let original = CharacterRevision::new(numeric_u64(row, "original_character_revision")?)
        .map_err(invalid)?;
    let committed = CharacterRevision::new(numeric_u64(row, "committed_character_revision")?)
        .map_err(invalid)?;
    let charm = CharmKey::new(row.try_get::<String, _>("charm_key")?)
        .map_err(|_| DurabilityError::InvalidStoredState)?;
    let category = match row.try_get::<i16, _>("charm_category")? {
        CATEGORY_MAJOR => CharmCategory::Major,
        CATEGORY_MINOR => CharmCategory::Minor,
        _ => return Err(DurabilityError::InvalidStoredState),
    };
    let effect = match row.try_get::<i16, _>("command_kind")? {
        KIND_UNLOCK => {
            let small = |column: &str| -> std::result::Result<u8, DurabilityError> {
                row.try_get::<Option<i16>, _>(column)?
                    .and_then(|value| u8::try_from(value).ok())
                    .ok_or(DurabilityError::InvalidStoredState)
            };
            CharmCommandEffect::Unlocked {
                stage_before: small("stage_before")?,
                stage_after: CharmStage::new(small("stage_after")?)
                    .map_err(|_| DurabilityError::InvalidStoredState)?,
                cost: row
                    .try_get::<Option<i64>, _>("stage_cost")?
                    .and_then(|value| u32::try_from(value).ok())
                    .ok_or(DurabilityError::InvalidStoredState)?,
            }
        }
        KIND_RESET => CharmCommandEffect::Reset {
            fee_gold_units: row
                .try_get::<Option<i64>, _>("fee_gold_units")?
                .and_then(|n| u64::try_from(n).ok())
                .ok_or(DurabilityError::InvalidStoredState)?,
        },
        KIND_ASSIGN => CharmCommandEffect::Assigned { race: race(row)? },
        KIND_REMOVE => CharmCommandEffect::Removed {
            race: race(row)?,
            fee_gold_units: row
                .try_get::<Option<i64>, _>("fee_gold_units")?
                .and_then(|value| u64::try_from(value).ok())
                .ok_or(DurabilityError::InvalidStoredState)?,
        },
        _ => return Err(DurabilityError::InvalidStoredState),
    };
    Ok(CommittedCharmCommand {
        occurrence,
        character_id: character,
        original_character_revision: original,
        committed_character_revision: committed,
        charm,
        category,
        effect,
    })
}

fn race(row: &sqlx::postgres::PgRow) -> std::result::Result<BestiaryRaceKey, DurabilityError> {
    row.try_get::<Option<String>, _>("race_key")?
        .and_then(|value| BestiaryRaceKey::new(value).ok())
        .ok_or(DurabilityError::InvalidStoredState)
}

fn check_view_request(request: &mut CharmProgressionReadRequest) -> Result<()> {
    if !valid_revision(&request.catalogue_revision)
        || request.races.len() > MAX_VIEW_RACES
        || request
            .catalogue
            .definitions()
            .take(MAX_VIEW_CHARMS + 1)
            .count()
            > MAX_VIEW_CHARMS
    {
        return Err(CharmStateError::InvalidInput);
    }
    request.races.sort_unstable();
    if request.races.windows(2).any(|keys| keys[0] == keys[1]) {
        return Err(CharmStateError::InvalidInput);
    }
    Ok(())
}

/// Read under the character root lock held for both the command and its projection.
/// Replayed receipts are resolved before pricing a new reset.
async fn first_reset_free(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    character_id: CharacterId,
) -> std::result::Result<bool, DurabilityError> {
    Ok(sqlx::query_scalar("SELECT NOT EXISTS(SELECT 1 FROM game_character_charm_receipts WHERE character_id=encode($1,'hex')::uuid AND command_kind=4 AND reset_generation=0)")
        .bind(character_id.as_bytes().as_slice()).fetch_one(&mut **tx).await?)
}

async fn load_progression_snapshot<F: CharmFacts>(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    character_id: CharacterId,
    character_revision: CharacterRevision,
    request: &CharmProgressionReadRequest,
    facts: &F,
) -> std::result::Result<CharacterCharmProgressionSnapshot, DurabilityError> {
    let state = load_charm_state(tx, character_id).await?;
    let keys: Vec<_> = request.races.iter().map(BestiaryRaceKey::as_str).collect();
    let rows = sqlx::query(
        "SELECT wanted.race_key, p.kill_count \
           FROM unnest($2::text[]) wanted(race_key) \
           JOIN LATERAL (SELECT kill_count FROM game_character_bestiary_progress \
             WHERE character_id = encode($1,'hex')::uuid \
               AND race_key = wanted.race_key LIMIT 1) p ON true \
          ORDER BY wanted.race_key",
    )
    .bind(character_id.as_bytes().as_slice())
    .bind(&keys)
    .fetch_all(&mut **tx)
    .await?;
    let mut bestiary_counts = BTreeMap::new();
    for row in rows {
        let key = BestiaryRaceKey::new(row.try_get::<String, _>("race_key")?)
            .map_err(|_| DurabilityError::InvalidStoredState)?;
        let count = u32::try_from(row.try_get::<i64, _>("kill_count")?)
            .map_err(|_| DurabilityError::InvalidStoredState)?;
        bestiary_counts.insert(key, count);
    }
    let mut points = facts.completed_entry_charm_points(tx, character_id).await?;
    points.extend(echo_warden::earned_points(tx, character_id).await?);
    let promoted = facts.promoted(tx, character_id).await?;
    let slot_entitlement = facts.slot_entitlement(tx, character_id).await?;
    let balance = derive_balance(&request.catalogue, &state.unlocks, points, promoted)
        .map_err(|_| DurabilityError::InvalidStoredState)?;
    Ok(CharacterCharmProgressionSnapshot {
        first_reset_free: first_reset_free(tx, character_id).await?,
        character_revision,
        state,
        bestiary_counts,
        balance,
        slot_entitlement,
    })
}

async fn load_charm_state(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    character_id: CharacterId,
) -> std::result::Result<CharacterCharmState, DurabilityError> {
    let mut state = CharacterCharmState::default();
    let unlocks = sqlx::query(
        "SELECT charm_key, unlocked_stage FROM game_character_charm_unlocks \
          WHERE character_id = encode($1,'hex')::uuid ORDER BY charm_key LIMIT $2",
    )
    .bind(character_id.as_bytes().as_slice())
    .bind(i64::try_from(MAX_VIEW_CHARMS + 1).map_err(|_| DurabilityError::InvalidStoredState)?)
    .fetch_all(&mut **tx)
    .await?;
    if unlocks.len() > MAX_VIEW_CHARMS {
        return Err(DurabilityError::InvalidStoredState);
    }
    for row in unlocks {
        let key = CharmKey::new(row.try_get::<String, _>("charm_key")?)
            .map_err(|_| DurabilityError::InvalidStoredState)?;
        let stage = u8::try_from(row.try_get::<i16, _>("unlocked_stage")?)
            .ok()
            .and_then(|value| CharmStage::new(value).ok())
            .ok_or(DurabilityError::InvalidStoredState)?;
        state.unlocks.insert(key, stage);
    }
    let assignments = sqlx::query(
        "SELECT charm_key, race_key FROM game_character_charm_assignments \
          WHERE character_id = encode($1,'hex')::uuid ORDER BY charm_key LIMIT $2",
    )
    .bind(character_id.as_bytes().as_slice())
    .bind(i64::try_from(MAX_VIEW_CHARMS + 1).map_err(|_| DurabilityError::InvalidStoredState)?)
    .fetch_all(&mut **tx)
    .await?;
    if assignments.len() > MAX_VIEW_CHARMS {
        return Err(DurabilityError::InvalidStoredState);
    }
    for row in assignments {
        let key = CharmKey::new(row.try_get::<String, _>("charm_key")?)
            .map_err(|_| DurabilityError::InvalidStoredState)?;
        let race = BestiaryRaceKey::new(row.try_get::<String, _>("race_key")?)
            .map_err(|_| DurabilityError::InvalidStoredState)?;
        state.assignments.insert(key, race);
    }
    Ok(state)
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use crate::domain::charm::CharmDefinition;
    use crate::foundation::{
        ChannelId, ConnectionGeneration, GameSessionId, ScopeOwnershipGeneration, WorldId,
    };
    use oteryn_gameplay_progression::charm_effects::CharmStateRead;

    #[test]
    fn charm_expansion_discounts_removal_price_by_twenty_five_percent() {
        assert_eq!(
            removal_fee_gold(140, CharmSlotEntitlement::Free),
            Some(14_000)
        );
        assert_eq!(
            removal_fee_gold(140, CharmSlotEntitlement::CharmExpansion),
            Some(10_500)
        );
    }

    #[test]
    fn combat_view_returns_only_assignments_for_the_requested_race() {
        let mut character_bytes = [7; 16];
        character_bytes[6] = 0x77;
        character_bytes[8] = 0x87;
        let character = CharacterId::from_bytes(character_bytes).expect("character");
        let wound = CharmKey::new("oteryn:charm.wound").expect("charm");
        let dodge = CharmKey::new("oteryn:charm.dodge").expect("charm");
        let rat = BestiaryRaceKey::new("oteryn:creature.rat").expect("race");
        let wolf = BestiaryRaceKey::new("oteryn:creature.wolf").expect("race");
        let state = CharacterCharmState {
            unlocks: BTreeMap::from([
                (wound.clone(), CharmStage::new(2).expect("stage")),
                (dodge.clone(), CharmStage::new(3).expect("stage")),
            ]),
            assignments: BTreeMap::from([(wound, rat), (dodge, wolf)]),
        };
        let view = CombatCharmState::new(character, state);

        assert_eq!(view.character(), character_bytes);
        assert_eq!(
            view.assignments_for_race("oteryn:creature.rat")
                .expect("assignment"),
            [
                oteryn_gameplay_progression::charm_effects::CharmAssignment {
                    charm_key: "oteryn:charm.wound".to_owned(),
                    unlocked_stage: 2,
                }
            ]
        );
    }

    #[test]
    fn production_bestiary_facts_bound_current_generation_keys() {
        let entries = |count| {
            (0..count).map(|i| BestiaryCharmEntry {
                race: BestiaryRace::new(
                    format!("oteryn:creature.race{i}"),
                    "definition-r1",
                    vec![1, 2, 3],
                )
                .expect("bounded race"),
                charm_points: 1,
            })
        };
        let maximal = BestiaryCharmFacts::new(entries(MAX_VIEW_RACES)).expect("maximum");
        assert_eq!(maximal.entries.len(), MAX_VIEW_RACES);
        assert!(matches!(
            BestiaryCharmFacts::new(entries(MAX_VIEW_RACES + 1)),
            Err(CharmStateError::InvalidInput)
        ));
    }

    fn id(seed: u8) -> [u8; 16] {
        [
            seed, 2, 3, 4, 5, 6, 0x70, 8, 0x80, 10, 11, 12, 13, 14, 15, seed,
        ]
    }

    fn catalogue() -> CharmCatalogue {
        CharmCatalogue::new([
            CharmDefinition {
                key: CharmKey::new("oteryn:charm.wound").expect("key"),
                category: CharmCategory::Major,
                stage_costs: [240, 360, 1200],
            },
            CharmDefinition {
                key: CharmKey::new("oteryn:charm.gut").expect("key"),
                category: CharmCategory::Minor,
                stage_costs: [100, 150, 225],
            },
        ])
        .expect("catalogue")
    }

    fn request() -> CharmCommandRequest {
        CharmCommandRequest {
            occurrence: CharmCommandOccurrence::from_bytes(id(1)).expect("occurrence"),
            command: CharmCommand::Assign {
                charm: CharmKey::new("oteryn:charm.wound").expect("key"),
                race: BestiaryRaceKey::new("oteryn:creature.rat").expect("race"),
            },
            catalogue_revision: "content-1".into(),
            catalogue: catalogue(),
        }
    }

    fn fence() -> CurrentCharacterGameplayFence {
        CurrentCharacterGameplayFence {
            character_id: CharacterId::from_bytes(id(2)).expect("character"),
            game_session_id: GameSessionId::decode(&id(3)).expect("session"),
            connection_generation: ConnectionGeneration::new(1).expect("connection"),
            character_lease_generation: 1,
            runtime_scope: RuntimeScopeRefV1::channel(
                WorldId::decode(&id(4)).expect("world"),
                ChannelId::decode(&id(5)).expect("channel"),
            ),
            scope_ownership_generation: ScopeOwnershipGeneration::new(1).expect("scope"),
            expected_character_revision: CharacterRevision::new(1).expect("revision"),
        }
    }

    fn binding(fence: &CurrentCharacterGameplayFence, request: &CharmCommandRequest) -> Vec<u8> {
        let digest = catalogue_digest(&request.catalogue).expect("digest");
        command_binding(fence, request, &digest).expect("binding")
    }

    #[test]
    fn binding_excludes_retry_local_authority_but_includes_every_semantic_input() {
        let original = binding(&fence(), &request());
        assert_eq!(original.len(), 33);

        let mut reconnected = fence();
        reconnected.game_session_id = GameSessionId::decode(&id(9)).expect("session");
        reconnected.connection_generation = ConnectionGeneration::new(7).expect("connection");
        reconnected.character_lease_generation = 8;
        reconnected.scope_ownership_generation = ScopeOwnershipGeneration::new(9).expect("scope");
        assert_eq!(binding(&reconnected, &request()), original);

        let mut revision = fence();
        revision.expected_character_revision = CharacterRevision::new(2).expect("revision");
        assert_ne!(binding(&revision, &request()), original);

        let mut race = request();
        race.command = CharmCommand::Assign {
            charm: CharmKey::new("oteryn:charm.wound").expect("key"),
            race: BestiaryRaceKey::new("oteryn:creature.wolf").expect("race"),
        };
        assert_ne!(binding(&fence(), &race), original);

        let mut unlock = request();
        unlock.command = CharmCommand::UnlockNextStage {
            charm: CharmKey::new("oteryn:charm.wound").expect("key"),
        };
        assert_ne!(binding(&fence(), &unlock), original);

        let mut revision_text = request();
        revision_text.catalogue_revision = "content-2".into();
        assert_ne!(binding(&fence(), &revision_text), original);

        let mut cost = request();
        cost.catalogue = CharmCatalogue::new([CharmDefinition {
            key: CharmKey::new("oteryn:charm.wound").expect("key"),
            category: CharmCategory::Major,
            stage_costs: [240, 360, 1201],
        }])
        .expect("catalogue");
        assert_ne!(binding(&fence(), &cost), original);
    }

    #[test]
    fn bestiary_facts_reject_duplicate_and_non_bestiary_races() {
        let entry = |key: &str| BestiaryCharmEntry {
            race: BestiaryRace::new(key, "definition-r1", vec![1, 2, 3]).expect("race"),
            charm_points: 5,
        };
        assert!(BestiaryCharmFacts::new([entry("oteryn:creature.rat")]).is_ok());
        assert!(matches!(
            BestiaryCharmFacts::new([entry("oteryn:creature.rat"), entry("oteryn:creature.rat")]),
            Err(CharmStateError::InvalidInput)
        ));
        assert!(matches!(
            BestiaryCharmFacts::new([entry("oteryn:item.rat")]),
            Err(CharmStateError::InvalidInput)
        ));
    }

    #[test]
    fn catalogue_digest_covers_category_and_every_cost() {
        let base = catalogue_digest(&catalogue()).expect("digest");
        let recategorised = CharmCatalogue::new([
            CharmDefinition {
                key: CharmKey::new("oteryn:charm.wound").expect("key"),
                category: CharmCategory::Minor,
                stage_costs: [240, 360, 1200],
            },
            CharmDefinition {
                key: CharmKey::new("oteryn:charm.gut").expect("key"),
                category: CharmCategory::Minor,
                stage_costs: [100, 150, 225],
            },
        ])
        .expect("catalogue");
        assert_ne!(catalogue_digest(&recategorised).expect("digest"), base);
    }

    #[test]
    fn invalid_occurrence_revision_and_scope_fail_before_database_work() {
        assert!(matches!(
            CharmCommandOccurrence::from_bytes([0; 16]),
            Err(CharmStateError::InvalidInput)
        ));
        validate_request(&fence(), &request()).expect("valid");
        let mut revision = request();
        revision.catalogue_revision = "-bad".into();
        assert!(matches!(
            validate_request(&fence(), &revision),
            Err(CharmStateError::InvalidInput)
        ));
        let mut lease = fence();
        lease.character_lease_generation = 0;
        assert!(matches!(
            validate_request(&lease, &request()),
            Err(CharmStateError::InvalidInput)
        ));
        let mut instance = fence();
        instance.runtime_scope =
            RuntimeScopeRefV1::instance(WorldId::decode(&id(4)).expect("world"), id(6))
                .expect("instance scope");
        assert!(matches!(
            validate_request(&instance, &request()),
            Err(CharmStateError::InvalidInput)
        ));
    }
}
