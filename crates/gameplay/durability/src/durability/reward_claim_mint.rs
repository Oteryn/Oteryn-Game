//! DUR-03 reward-claim MINT into the equipped main backpack (reward chest
//! decisions D40-D42 and §5.1 D92; child `CHEST-1`).
//!
//! A player USE of a reward chest mints exactly one fresh live item directly
//! into a new entry of the character's equipped main backpack and records the
//! character's RewardClaim in one DUR-03 transaction with its receipt
//! and audit event. This component owns durable admission, application,
//! idempotency and reconciliation. It does not prove that the USE was
//! legitimately ingested or which placement was used (GAME-INTERACTION, D39)
//! nor resolve the claim and item facts from Content: the caller supplies
//! them from the current compatible Content.
//!
//! `once` claims keep `next_allowed_at` NULL. Cooldown claims set it from the
//! successful mint time. Each mint starts with a fresh backpack entry. W15b also
//! admits a source-authored container with at most 20 direct children. Its
//! complete frozen plan, the root and every child's one-item audit event
//! commit in one physical transaction. No single audit event expands a bag.
//! Room (D92): the main backpack needs a free direct entry,
//! `current_entry_count < definition_capacity`; the native bundle producer
//! also weighs the full incoming plan and current carried custody. A claim without room is
//! refused with nothing written, and the player can make room and retry.
//!
//! Lifecycle of one logical reward-claim MINT, keyed by its full CommandRef:
//! 1. [`DurabilityRoot::freeze_reward_claim_mint`] validates the intent,
//!    checks the complete current fence and that the claim is admissible now,
//!    then reserves TransactionId, EventId, ItemInstanceId, the trusted
//!    timestamp and a zero DUR03-RL-08 budget in its own transaction. A
//!    refusal writes nothing.
//! 2. [`DurabilityRoot::commit_reward_claim_mint`] re-checks the fence,
//!    rereads the authoritative before-state under the `character_root` row
//!    lock, materializes the placement and the exact event bytes, and commits
//!    the item, its backpack entry, the RewardClaim, the receipt and the audit
//!    event together.
//! 3. [`DurabilityRoot::reconcile_reward_claim_mint`] reads the receipt after
//!    an unknown outcome under the current recovery fence.
//!
//! D40 idempotency: the RewardClaim row is unique per (character, claim). The
//! same CommandRef returns its first outcome. A fresh command can repeat a
//! cooldown claim when its stored window elapses. GAME-INTERACTION §17.2: while another CommandRef's
//! MINT of the same (character, claim) is pending (reserved, no receipt,
//! still able to commit), a new CommandRef is refused with
//! [`RewardClaimRefusal::ClaimPending`]; the pending CommandRef itself is
//! resumed or reconciled instead. The fence is the B3-1 TRANSFER fence
//! ([`super::item_transfer::character_item_fence_is_current`]);
//! `CharacterRevision` is never read as a fence nor written.
//!
//! Achievement (Achievement owner contract §3 and §5 step 4; chest decisions
//! §6): a chest's `placement.achievement` rides on the request with the
//! caller's resolution against the world's current catalogue, and is part of
//! the intent binding. The commit transaction records the grant request and
//! consumes it into the account's fact after the fence and the
//! `character_root` row lock, together with the claim. The source event is
//! the claim itself, (Character, claim family, claim production key), so a
//! replay can never request it twice. A key the catalogue lacks is refused
//! before anything is reserved; a retired key grants nothing and the claim
//! commits.
//!
//! Quest obligation (QUEST-STATE-0 §5.4, QUEST-STATE-1): a chest that also
//! advances a quest names its transition on the request, part of the intent
//! binding. The claim stays item-only (composition rule 1): its commit inserts
//! one `PENDING` obligation row with the receipt and locks no quest track, and
//! `durability::quest_state` later requests the transition with the obligation
//! as its cause. A claim that would make more than `QUESTSTATE0-RL-07` open
//! obligations for the Character is refused with
//! [`RewardClaimRefusal::ObligationsFull`] before anything is written.
//!
//! Notice (ACHIEVEMENT-0 §5, ACH-NOTIFY-1, ACH-NOTIFY-2): a commit returns a
//! [`GrantNotice`]. A `Granted` grant carries its key and the account's fact
//! keys, read in the same transaction after the insert. Every commit pass
//! takes the EXCLUSIVE admission locks first, so concurrent reward-claim
//! grants are serialized and each one reads an exact watermark. The read is
//! read-only and bounded by the caller's catalogue size plus one: more rows
//! than catalogue keys is an invalid state, reported as
//! [`GrantNotice::Unknown`], never truncated. `AlreadyHeld`, `Retired` and a
//! replayed CommandRef return [`GrantNotice::None`].

use super::account_achievement::{
    AchievementCatalogueLookup, AchievementGrantError, AchievementGrantOutcome,
    AchievementGrantRequest, AchievementSourceEvent, FencedGrantingCharacter,
    record_achievement_grant, valid_key,
};
use super::character_authority::{
    ReconciledCharacterAuthority, SERVER_BUILD_ID, assert_recovery_fence,
};
use super::character_progression::valid_revision;
use super::db::{
    FinalSemanticPass, begin_semantic_transaction, begin_type2_transaction,
    commit_semantic_transaction, lock_admission_relations, lock_session_writers,
};
use super::item_mint::{TypedDefinitionRef, uuid_text};
use super::item_mint_audit::{
    self as mint_audit, AuditError, ITEM_LIFECYCLE_LIVE, OneItemStateV1, RL08_RETRY_WORK_UNITS_MAX,
    SelectedType2Tuple,
};
use super::item_transfer::{
    BackpackEntry, ContainerEntryPosition, CurrentCharacterItemFence,
    GAMEITEM01_CONTAINER_ENTRIES_MAX, InventoryItem, ItemDefinitionFacts, ItemStackClass,
    ItemTransferError, ItemTransferRefusal, character_item_fence_is_current, definition_message,
    entry_message, load_entries, load_slot, push_facts, push_text, scope_of, stack_maximum,
    validate_facts,
};
use super::item_transfer_audit::{OneItemCommandRefV1, OneItemInventoryV1};
use super::reward_claim_mint_audit::{
    self as audit, OneItemRewardClaimCauseV1, OneItemRewardClaimMintV1,
    REWARD_CLAIM_MINT_TYPED_CAUSE, RewardClaimMintEventIdentity,
};
use super::runtime_scope_assignment::NodeIncarnationProof;
use super::{DurabilityError, DurabilityRoot};
use crate::character_recovery_fence::CharacterRecoveryFenceV1;
use crate::domain::CharacterId;
use crate::durability::db::commit_semantic_read;
use crate::foundation::CommandRef;
use oteryn_gameplay_quests::quest::{QUESTSTATE0_RL_07, valid_quest_key};
use sha2::{Digest, Sha256};
use sqlx::Row;

mod additional;
mod arena;
mod backpack_outputs;
mod belt;
pub use belt::ClaimDestination;
pub mod boss_reward;
pub(super) mod bundled_letters;
mod cake;
pub use cake::BRUTUS;
mod charges;
mod claimed;
mod contents;
pub mod corpse_use;
pub mod falcon;
pub(in crate::durability) mod fathers_burden;
mod fluid;
mod grizzly;
mod kill_gate;
mod monk;
pub(crate) mod quest;
mod quest_actor_conditions;
mod quest_corpse;
pub mod quest_creature;
mod quest_participants;
pub mod quest_peer;
mod whisper_moss;
pub use quest::{QuestCarriedUse, QuestRewardAdmission, QuestRewardFeePayment};
pub use quest_actor_conditions::{QuestActorConditionProof, active_conditions};
mod santa;
pub use santa::{
    SANTA_PRESENT_CLAIM, SantaPresentRequest, santa_present_items,
};
mod soul_war;
mod tibiadrome;
mod viola_book;

type Result<T> = std::result::Result<T, RewardClaimMintError>;
type Pass<T> = std::result::Result<std::result::Result<T, RewardClaimMintError>, DurabilityError>;
const INTENT_BINDING_VERSION: u8 = 2;
/// Opens the intent binding's quest transition section.
const QUEST_TRANSITION_TAG: u8 = 0x51;
/// Opens the intent binding's key number section.
const KEY_NUMBER_TAG: u8 = 0x4b;
/// Opens the optional, ordered direct-child intent. Empty legacy claims keep
/// their exact previous intent bytes.
const CONTENTS_TAG: u8 = 0x43;
const EVENT_TYPE_ID: i64 = mint_audit::EVENT_TYPE_ID as i64;
/// `source_kind` of the achievement grant requests a reward claim records.
pub const ACHIEVEMENT_SOURCE_KIND: &str = "oteryn:reward-claim";

/// The chest's achievement and the caller's lookup of its key in the world's
/// current catalogue (the runtime Achievement catalogue).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RewardClaimAchievement {
    pub key: String,
    pub catalogue: AchievementCatalogueLookup,
}

/// A fresh direct child of the claim's reward container, in donor order.
/// Nested container items may be empty; this shape never recursively expands them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RewardClaimMintContent {
    pub item: ItemDefinitionFacts,
    pub quantity: u32,
    pub key_number: Option<u16>,
    /// Public authored source text, never player-supplied writing.
    pub text: Option<String>,
    /// Source-resolved fluid subtype; no row means an empty container.
    pub fluid_subtype: Option<u8>,
    /// Exact source charge state; absence retains the definition default.
    pub charges_remaining: Option<u32>,
}

/// Complete semantic intent of one reward-claim MINT.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RewardClaimMintRequest {
    /// Rolling per-character window measured from the last successful mint.
    pub cooldown_hours: Option<std::num::NonZeroU16>,
    /// The actual FND-02 CommandRef of the player's USE.
    pub command: CommandRef,
    /// The claimed RewardClaim definition. Uniqueness is per (character,
    /// family, production key): a later revision never re-opens a claim.
    pub claim: TypedDefinitionRef,
    /// The server-resolved source of the claim: the placed chest's
    /// PlacementKey (D40, GAME-INTERACTION §5.5). Part of the intent, so the
    /// same CommandRef with another source conflicts.
    pub source_placement: String,
    /// Facts of the one top-level reward item's definition.
    pub item: ItemDefinitionFacts,
    pub quantity: u32,
    /// The exact complete container contents. No child is dropped on refusal.
    pub contents: Vec<RewardClaimMintContent>,
    /// Place additional outputs directly in the main backpack, rather than inside the root.
    pub backpack_outputs: bool,
    /// Additional top-level rewards, committed with this same claim.
    pub additional_items: Vec<RewardClaimMintContent>,
    /// Immutable source-authored text on the top-level reward.
    pub root_text: Option<String>,
    /// Source-resolved fluid subtype of the top-level reward.
    pub root_fluid_subtype: Option<u8>,
    /// Exact source charge state on the root reward.
    pub root_charges_remaining: Option<u32>,
    /// Facts of the equipped main backpack's definition.
    pub backpack: ItemDefinitionFacts,
    pub content_revision: String,
    pub ruleset_revision: String,
    pub sim_revision: String,
    /// The chest's achievement, granted with the claim; `None` grants none.
    pub achievement: Option<RewardClaimAchievement>,
    /// The chest's quest transition (an Oteryn key), recorded as a `PENDING`
    /// obligation with the claim; `None` records none.
    pub quest_transition: Option<String>,
    /// The key number of a key reward (WORLD-INTERACTION-0 §4.4), set once on the minted
    /// instance; `None` mints an item that is not a key.
    pub key_number: Option<u16>,
}

/// Refusal reasons. A refusal writes nothing and the player can retry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RewardClaimRefusal {
    /// The character already holds this `once` claim.
    AlreadyClaimed,
    /// Another CommandRef's MINT of this claim is still pending
    /// (GAME-INTERACTION §17.2); resume or reconcile that CommandRef instead.
    ClaimPending,
    /// A container reward has an unsupported native capacity or shape.
    RewardIsContainer,
    /// Unknown stack class (D82: fail closed).
    UnknownStackClass,
    /// A proven stack maximum of 0 or above GAMEITEM01-STACK-QUANTITY-MAX.
    UnsupportedStackMaximum,
    /// The reward quantity exceeds the definition's stack maximum.
    QuantityAboveStackMaximum,
    /// No main backpack is equipped.
    NoMainBackpack,
    /// The supplied backpack facts do not describe the equipped backpack.
    DefinitionMismatch,
    /// A main backpack capacity of 0 or above GAMEITEM01-CONTAINER-ENTRIES-MAX.
    UnsupportedContainerCapacity,
    /// No free direct entry in the main backpack (D92).
    MainBackpackFull,
    /// The real carried custody graph plus the reward exceeds native capacity.
    CarryingCapacity,
    /// The Character already has `QUESTSTATE0-RL-07` open quest obligations.
    ObligationsFull,
}

/// The facts of one `Granted` grant, for its post-commit notice (ACH-NOTIFY-1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GrantedAchievementNotice {
    pub achievement_key: String,
    /// Every fact key of the account after the grant, in key order.
    pub account_fact_keys: Vec<String>,
}

/// What a commit's grant tells its post-commit notice (ACH-NOTIFY-2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GrantNotice {
    /// No grant applied, or it was `AlreadyHeld` or `Retired`, or the
    /// CommandRef was a replay.
    None,
    /// The grant committed with `Granted`.
    Granted(GrantedAchievementNotice),
    /// The grant committed with `Granted`, but the account held more facts
    /// than the catalogue has keys: an invalid state. The grant stays durable.
    Unknown,
}

/// Terminal committed result of one CommandRef.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommittedRewardClaimMint {
    pub transaction_id: [u8; 16],
    pub event_id: [u8; 16],
    pub item_instance_id: [u8; 16],
    pub occurred_at_unix_ms: i64,
    pub envelope_sha256: [u8; 32],
    pub quantity: u32,
    pub destination: ClaimDestination,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RewardClaimMintOutcome {
    Committed(CommittedRewardClaimMint),
    /// The CommandRef already claimed; this is its original result.
    AlreadyCommitted(CommittedRewardClaimMint),
}

#[derive(Debug)]
pub enum RewardClaimMintError {
    /// Malformed or oversize input; never truncated.
    InvalidInput,
    /// A registered DUR-03 ceiling (including RL-08) was exceeded.
    CapacityExceeded,
    /// A current recovery, session, lease, scope, node or binding fence
    /// rejected the claim.
    AuthorityRejected,
    /// The claim is not admissible in the current state.
    Refused(RewardClaimRefusal),
    /// The CommandRef was already used with a different intent.
    ConflictingCause,
    /// A frozen identity is bound to a different cause.
    ConflictingCandidate,
    /// The world's catalogue lacks the chest's achievement: nothing is
    /// reserved, minted, claimed or granted.
    UnknownAchievement,
    Unavailable(DurabilityError),
}

impl From<DurabilityError> for RewardClaimMintError {
    fn from(error: DurabilityError) -> Self {
        Self::Unavailable(error)
    }
}

impl From<AuditError> for RewardClaimMintError {
    fn from(error: AuditError) -> Self {
        match error {
            AuditError::InvalidInput => Self::InvalidInput,
            AuditError::CapacityExceeded => Self::CapacityExceeded,
        }
    }
}

impl From<AchievementGrantError> for RewardClaimMintError {
    fn from(error: AchievementGrantError) -> Self {
        match error {
            AchievementGrantError::InvalidInput => Self::InvalidInput,
            AchievementGrantError::AuthorityRejected => Self::AuthorityRejected,
            AchievementGrantError::UnknownAchievement => Self::UnknownAchievement,
            AchievementGrantError::ConflictingSourceEvent => Self::ConflictingCandidate,
            AchievementGrantError::Unavailable(error) => Self::Unavailable(error),
        }
    }
}

/// Shared B3-1 helpers report input errors as TRANSFER errors.
fn from_transfer_input(error: ItemTransferError) -> RewardClaimMintError {
    match error {
        ItemTransferError::CapacityExceeded => RewardClaimMintError::CapacityExceeded,
        _ => RewardClaimMintError::InvalidInput,
    }
}

impl std::fmt::Display for RewardClaimMintError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidInput => formatter.write_str("invalid reward-claim MINT input"),
            Self::CapacityExceeded => formatter.write_str("reward-claim MINT capacity exceeded"),
            Self::AuthorityRejected => formatter.write_str("reward-claim MINT authority rejected"),
            Self::Refused(reason) => write!(formatter, "reward-claim MINT refused: {reason:?}"),
            Self::ConflictingCause => {
                formatter.write_str("reward-claim command was reused with different semantics")
            }
            Self::ConflictingCandidate => {
                formatter.write_str("reward-claim identity is bound to a different command")
            }
            Self::UnknownAchievement => {
                formatter.write_str("reward-claim achievement is not in the world catalogue")
            }
            Self::Unavailable(error) => {
                write!(
                    formatter,
                    "reward-claim MINT storage is unavailable: {error:?}"
                )
            }
        }
    }
}

impl std::error::Error for RewardClaimMintError {}

/// Frozen candidate of one logical reward-claim MINT: a process-local view of
/// its durable reservation. Deliberately not `Clone`.
#[derive(Debug)]
pub struct RewardClaimMintCandidate {
    request: RewardClaimMintRequest,
    character_id: CharacterId,
    transaction_id: [u8; 16],
    event_id: [u8; 16],
    item_instance_id: [u8; 16],
    occurred_at_unix_ms: i64,
    intent_binding: [u8; 33],
    work_units_used: u8,
}

impl RewardClaimMintCandidate {
    #[must_use]
    pub const fn transaction_id(&self) -> &[u8; 16] {
        &self.transaction_id
    }
    #[must_use]
    pub const fn event_id(&self) -> &[u8; 16] {
        &self.event_id
    }
    #[must_use]
    pub const fn item_instance_id(&self) -> &[u8; 16] {
        &self.item_instance_id
    }
    #[must_use]
    pub const fn occurred_at_unix_ms(&self) -> i64 {
        self.occurred_at_unix_ms
    }
    #[must_use]
    pub const fn work_units_used(&self) -> u8 {
        self.work_units_used
    }
}

/// Authoritative before-state read under the `character_root` row lock.
pub struct RewardPlanInput<'a> {
    pub item: &'a ItemDefinitionFacts,
    pub quantity: u32,
    pub backpack: &'a ItemDefinitionFacts,
    pub already_claimed: bool,
    /// Another CommandRef's MINT of this claim is pending.
    pub claim_pending: bool,
    pub slot: Option<&'a InventoryItem>,
    pub entries: &'a [BackpackEntry],
}

fn from_stack_refusal(refusal: ItemTransferRefusal) -> RewardClaimRefusal {
    match refusal {
        ItemTransferRefusal::UnknownStackClass => RewardClaimRefusal::UnknownStackClass,
        _ => RewardClaimRefusal::UnsupportedStackMaximum,
    }
}

/// Pure D92 admission and placement: the new entry takes the highest
/// existing ordinal plus one and nothing is renumbered.
pub fn plan_reward_claim_mint(
    input: &RewardPlanInput<'_>,
) -> std::result::Result<ContainerEntryPosition, RewardClaimRefusal> {
    use RewardClaimRefusal as Refusal;
    if input.already_claimed {
        return Err(Refusal::AlreadyClaimed);
    }
    if input.claim_pending {
        return Err(Refusal::ClaimPending);
    }
    if input.item.container_capacity.is_some_and(|capacity| {
        capacity == 0 || input.quantity != 1 || input.item.stack != ItemStackClass::NonStackable
    }) {
        return Err(Refusal::RewardIsContainer);
    }
    let (maximum, _) = stack_maximum(input.item.stack).map_err(from_stack_refusal)?;
    if input.quantity == 0 || input.quantity > maximum {
        return Err(Refusal::QuantityAboveStackMaximum);
    }
    let slot = input.slot.ok_or(Refusal::NoMainBackpack)?;
    if input.backpack.definition != slot.definition {
        return Err(Refusal::DefinitionMismatch);
    }
    let capacity = input
        .backpack
        .container_capacity
        .ok_or(Refusal::DefinitionMismatch)?;
    if capacity == 0 || capacity > GAMEITEM01_CONTAINER_ENTRIES_MAX {
        return Err(Refusal::UnsupportedContainerCapacity);
    }
    let count = u32::try_from(input.entries.len()).unwrap_or(u32::MAX);
    if count >= capacity {
        return Err(Refusal::MainBackpackFull);
    }
    let next = input
        .entries
        .iter()
        .map(|entry| entry.placement_ordinal)
        .max()
        .unwrap_or(0)
        .checked_add(1)
        .ok_or(Refusal::MainBackpackFull)?;
    Ok(ContainerEntryPosition {
        parent_item_instance_id: slot.item_instance_id,
        placement_ordinal: next,
    })
}

/// Owned copy of the frozen candidate moved into one database pass.
struct FrozenClaim {
    request: RewardClaimMintRequest,
    character_id: CharacterId,
    transaction_id: [u8; 16],
    event_id: [u8; 16],
    item_instance_id: [u8; 16],
    occurred_at_unix_ms: i64,
    intent_binding: [u8; 33],
}

impl FrozenClaim {
    fn of(candidate: &RewardClaimMintCandidate) -> Self {
        Self {
            request: candidate.request.clone(),
            character_id: candidate.character_id,
            transaction_id: candidate.transaction_id,
            event_id: candidate.event_id,
            item_instance_id: candidate.item_instance_id,
            occurred_at_unix_ms: candidate.occurred_at_unix_ms,
            intent_binding: candidate.intent_binding,
        }
    }
}

/// The durable reservation row of one CommandRef.
struct Reservation {
    character_id: CharacterId,
    world_id: [u8; 16],
    channel_id: [u8; 16],
    transaction_id: [u8; 16],
    event_id: [u8; 16],
    item_instance_id: [u8; 16],
    occurred_at_unix_ms: i64,
    work_units_used: u8,
}

impl DurabilityRoot {
    /// Validate the intent and reserve the logical reward-claim MINT of this
    /// CommandRef, or resume its reservation with the same identities and
    /// budget. A new reservation, and the resumption of one without a
    /// receipt, require the complete current fence and a claim admissible
    /// now; a refusal writes nothing. This grants nothing and mints nothing.
    pub async fn freeze_reward_claim_mint(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        request: RewardClaimMintRequest,
    ) -> Result<RewardClaimMintCandidate> {
        self.freeze_reward_claim_mint_with_weights(authority, node, fence, request, None)
            .await
    }

    /// Weigh the complete bundle reward before reservation, so capacity
    /// refusal leaves no pending claim that could obstruct a new command.
    pub async fn freeze_reward_claim_mint_weighted(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        request: RewardClaimMintRequest,
        weights: &dyn super::item_transfer::ItemWeightLookup,
    ) -> Result<RewardClaimMintCandidate> {
        if !contents::weight_pin_matches(&request, weights) {
            return Err(RewardClaimMintError::InvalidInput);
        }
        self.freeze_reward_claim_mint_with_weights(authority, node, fence, request, Some(weights))
            .await
    }

    async fn freeze_reward_claim_mint_with_weights(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        request: RewardClaimMintRequest,
        weights: Option<&dyn super::item_transfer::ItemWeightLookup>,
    ) -> Result<RewardClaimMintCandidate> {
        validate_request(&request)?;
        if weights.is_none() && request.item.container_capacity.is_some() {
            return Err(RewardClaimMintError::Refused(
                RewardClaimRefusal::RewardIsContainer,
            ));
        }
        if whisper_moss::is_replacement(&request.claim.production_key) {
            return Err(RewardClaimMintError::InvalidInput);
        }
        let original_binding = intent_binding(&request, fence.character_id)?;
        let recovery = authority
            .record_for(self)
            .map_err(|_| RewardClaimMintError::AuthorityRejected)?;
        let node = node.clone();
        let mut weight_context = weights;
        let (request, reservation, intent_binding) = self
            .issue_semantic_pass_in_turn()
            .await?
            .run_with_context(&mut weight_context, move |holder, deadline, weights| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    lock_admission_relations(&mut tx).await?;
                    lock_cause(&mut tx, request.command).await?;
                    let stored_row = load_reservation(&mut tx, request.command).await?;
                    let mut request = request;
                    if whisper_moss::is_original(&request) {
                        let stored = stored_row
                            .as_ref()
                            .map(|row| row.try_get::<String, _>("claim_production_key"))
                            .transpose()?;
                        if let Some(key) =
                            whisper_moss::resolve(&mut tx, fence.character_id, stored).await?
                        {
                            request.claim.production_key = key;
                        }
                    }
                    let changed = bundled_letters::omit_delivered(&mut tx, fence.character_id, &mut request).await?;
                    let intent_binding =
                        if changed || whisper_moss::is_replacement(&request.claim.production_key) {
                            match intent_binding(&request, fence.character_id) {
                                Ok(binding) => binding,
                                Err(error) => return Ok(Err(error)),
                            }
                        } else {
                            original_binding
                        };
                    if let Some(row) = stored_row {
                        if row.try_get::<bool, _>("retired")? {
                            return Ok(Err(RewardClaimMintError::ConflictingCandidate));
                        }
                        let stored: Vec<u8> = row.try_get("intent_binding")?;
                        if stored != intent_binding {
                            return Ok(Err(RewardClaimMintError::ConflictingCause));
                        }
                        let reservation = decode_reservation(&row)?;
                        if !contents::reservation_matches(&row, &request, &reservation)?
                            || !additional::reservation_matches(&row, &request, &reservation)?
                        {
                            return Ok(Err(RewardClaimMintError::ConflictingCandidate));
                        }
                        if load_receipt(&mut tx, request.command).await?.is_none() {
                            if let Err(error) =
                                admit(&mut tx, &node, &fence, &request, &reservation).await?
                            {
                                return Ok(Err(error));
                            }
                            if let Some(weights) = *weights
                                && let Err(error) = contents::check_capacity(
                                    &mut tx,
                                    fence.character_id,
                                    reservation.world_id,
                                    &request,
                                    weights,
                                )
                                .await?
                            {
                                return Ok(Err(error));
                            }
                        }
                        commit_semantic_transaction(tx, deadline).await?;
                        return Ok(Ok((request, reservation, intent_binding)));
                    }
                    let (world_id, channel_id) = match scope_of(&fence) {
                        Ok(scope) => scope,
                        Err(_) => return Ok(Err(RewardClaimMintError::AuthorityRejected)),
                    };
                    let row = sqlx::query(
                        "SELECT game_character_uuid_v7()::text AS transaction_id, \
                                game_character_uuid_v7()::text AS event_id, \
                                game_character_uuid_v7()::text AS item_instance_id, \
                                floor(extract(epoch FROM statement_timestamp())*1000)::bigint \
                                  AS occurred_at",
                    )
                    .fetch_one(&mut *tx)
                    .await?;
                    let reservation = Reservation {
                        character_id: fence.character_id,
                        world_id: *world_id.as_bytes(),
                        channel_id: *channel_id.as_bytes(),
                        transaction_id: uuid_text(row.try_get("transaction_id")?)?,
                        event_id: uuid_text(row.try_get("event_id")?)?,
                        item_instance_id: uuid_text(row.try_get("item_instance_id")?)?,
                        occurred_at_unix_ms: row.try_get("occurred_at")?,
                        work_units_used: 0,
                    };
                    if let Err(error) =
                        admit(&mut tx, &node, &fence, &request, &reservation).await?
                    {
                        return Ok(Err(error));
                    }
                    if let Some(weights) = *weights
                        && let Err(error) = contents::check_capacity(
                            &mut tx,
                            fence.character_id,
                            reservation.world_id,
                            &request,
                            weights,
                        )
                        .await?
                    {
                        return Ok(Err(error));
                    }
                    insert_reservation(&mut tx, &request, &intent_binding, &reservation).await?;
                    commit_semantic_transaction(tx, deadline).await?;
                    Ok(Ok((request, reservation, intent_binding)))
                })
            })
            .await??;
        Ok(RewardClaimMintCandidate {
            request,
            character_id: reservation.character_id,
            transaction_id: reservation.transaction_id,
            event_id: reservation.event_id,
            item_instance_id: reservation.item_instance_id,
            occurred_at_unix_ms: reservation.occurred_at_unix_ms,
            intent_binding,
            work_units_used: reservation.work_units_used,
        })
    }

    /// Durably charge one DUR03-RL-08 work unit to the reservation in its own
    /// committed transaction before the pass does any work.
    /// The holder stays checked out for the one pass the unit pays for, so a queued
    /// waiter cannot take it in between and leave the unit spent on nothing.
    async fn charge_reward_claim_mint_work_unit(
        &self,
        recovery: CharacterRecoveryFenceV1,
        candidate: &mut RewardClaimMintCandidate,
        retry_until: Option<tokio::time::Instant>,
    ) -> Result<FinalSemanticPass> {
        if candidate.work_units_used >= RL08_RETRY_WORK_UNITS_MAX {
            return Err(RewardClaimMintError::CapacityExceeded);
        }
        let command = candidate.request.command;
        let transaction_id = candidate.transaction_id;
        let charged = self
            .reward_claim_pass(retry_until)
            .await?
            .run_then_keep(&mut (), move |holder, deadline, _| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    let used = sqlx::query(
                        "UPDATE game_reward_claim_mint_reservations \
                            SET work_units_used = work_units_used + 1 \
                          WHERE game_session_id = encode($1,'hex')::uuid \
                            AND command_id = $2::text::numeric(20,0) \
                            AND transaction_id = encode($3,'hex')::uuid \
                            AND NOT retired AND work_units_used < $4 RETURNING work_units_used",
                    )
                    .bind(command.game_session_id().as_bytes().as_slice())
                    .bind(command.command_id().get().to_string())
                    .bind(transaction_id.as_slice())
                    .bind(i16::from(RL08_RETRY_WORK_UNITS_MAX))
                    .fetch_optional(&mut *tx)
                    .await?;
                    let Some(used) = used else {
                        let reserved = sqlx::query(
                            "SELECT 1 FROM game_reward_claim_mint_reservations \
                              WHERE game_session_id = encode($1,'hex')::uuid \
                                AND command_id = $2::text::numeric(20,0) \
                                AND transaction_id = encode($3,'hex')::uuid",
                        )
                        .bind(command.game_session_id().as_bytes().as_slice())
                        .bind(command.command_id().get().to_string())
                        .bind(transaction_id.as_slice())
                        .fetch_optional(&mut *tx)
                        .await?;
                        return Ok(Err(if reserved.is_some() {
                            RewardClaimMintError::CapacityExceeded
                        } else {
                            RewardClaimMintError::ConflictingCandidate
                        }));
                    };
                    let used = u8::try_from(used.try_get::<i16, _>("work_units_used")?)
                        .map_err(|_| DurabilityError::InvalidStoredState)?;
                    commit_semantic_transaction(tx, deadline).await?;
                    Ok(Ok(used))
                })
            })
            .await?;
        match charged {
            Ok((used, pass)) => {
                candidate.work_units_used = used;
                Ok(pass)
            }
            Err(RewardClaimMintError::CapacityExceeded) => {
                candidate.work_units_used = RL08_RETRY_WORK_UNITS_MAX;
                Err(RewardClaimMintError::CapacityExceeded)
            }
            Err(error) => Err(error),
        }
    }

    /// Commit one frozen reward-claim MINT. A CommandRef that already claimed
    /// returns its original result under the current recovery fence without
    /// reacquiring session authority; a changed intent conflicts. A new claim
    /// commits only under the complete current fence and with the
    /// authoritative before-state admitting it.
    pub async fn commit_reward_claim_mint(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        candidate: &mut RewardClaimMintCandidate,
    ) -> Result<RewardClaimMintOutcome> {
        self.commit_reward_claim_mint_noticed(authority, node, fence, candidate, None)
            .await
            .map(|(outcome, _)| outcome)
    }

    /// Deadline-bounded holder acquisition for qualification setup. The work-unit
    /// charge and the commit each execute once; only their holder checkout retries.
    pub async fn commit_reward_claim_mint_waiting(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        candidate: &mut RewardClaimMintCandidate,
        deadline: tokio::time::Instant,
    ) -> Result<RewardClaimMintOutcome> {
        self.commit_reward_claim_mint_with_weights(
            authority,
            node,
            fence,
            candidate,
            None,
            (None, Some(deadline)),
        )
        .await
        .map(|(outcome, _)| outcome)
    }

    async fn reward_claim_pass(
        &self,
        retry_until: Option<tokio::time::Instant>,
    ) -> std::result::Result<super::db::IssuedSemanticPass, DurabilityError> {
        // The reservation of this reward is already committed, so the command cannot be repeated
        // after a busy holder: it waits here, like a payment, instead of refusing the player.
        if retry_until.is_none()
            && !super::db::holder_wait_forbidden()
            && !super::db::is_background_holder()
        {
            return self.issue_payment_pass().await;
        }
        let mut waiter = None;
        reward_claim_pass_with(
            retry_until,
            || self.try_issue_semantic_pass(),
            |earliest, latest| {
                if waiter.is_none()
                    && let Some(deadline) = retry_until
                {
                    waiter = self.holder_waiter_by(deadline);
                }
                async move {
                    if !self.wait_holder_turn(earliest, latest).await {
                        self.wait_holder_retry(earliest, latest).await;
                    }
                }
            },
        )
        .await
    }
}

async fn reward_claim_pass_with<T, F: std::future::Future<Output = ()>>(
    retry_until: Option<tokio::time::Instant>,
    mut issue: impl FnMut() -> std::result::Result<T, DurabilityError>,
    mut wait: impl FnMut(tokio::time::Instant, tokio::time::Instant) -> F,
) -> std::result::Result<T, DurabilityError> {
    loop {
        let result = issue();
        let Some(deadline) = retry_until else {
            return result;
        };
        if !result
            .as_ref()
            .is_err_and(|error| error.is_holder_unavailable())
            || tokio::time::Instant::now() >= deadline
            || super::db::holder_wait_forbidden()
        {
            return result;
        }
        let now = tokio::time::Instant::now();
        let latest = (now + std::time::Duration::from_millis(250)).min(deadline);
        wait(
            (now + std::time::Duration::from_millis(50)).min(latest),
            latest,
        )
        .await;
        if tokio::time::Instant::now() >= deadline {
            return result;
        }
    }
}

impl DurabilityRoot {
    /// [`Self::commit_reward_claim_mint`], with the notice of the grant this
    /// commit made. `catalogue_len` is the size of the loaded Achievement
    /// catalogue, which bounds the account's fact keys; `None` reads nothing
    /// and returns [`GrantNotice::None`].
    pub async fn commit_reward_claim_mint_noticed(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        candidate: &mut RewardClaimMintCandidate,
        catalogue_len: Option<usize>,
    ) -> Result<(RewardClaimMintOutcome, GrantNotice)> {
        self.commit_reward_claim_mint_with_weights(
            authority,
            node,
            fence,
            candidate,
            catalogue_len,
            (None, None),
        )
        .await
    }

    /// Native bundle USE supplies the same pinned Content generation for
    /// every carried and incoming item. The complete reward is weighed before
    /// its root, child, claim, key or audit row is inserted.
    pub async fn commit_reward_claim_mint_weighted_noticed(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        candidate: &mut RewardClaimMintCandidate,
        catalogue_len: Option<usize>,
        weights: &dyn super::item_transfer::ItemWeightLookup,
    ) -> Result<(RewardClaimMintOutcome, GrantNotice)> {
        if !contents::weight_pin_matches(&candidate.request, weights) {
            return Err(RewardClaimMintError::InvalidInput);
        }
        self.commit_reward_claim_mint_with_weights(
            authority,
            node,
            fence,
            candidate,
            catalogue_len,
            (Some(weights), None),
        )
        .await
    }

    async fn commit_reward_claim_mint_with_weights(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        candidate: &mut RewardClaimMintCandidate,
        catalogue_len: Option<usize>,
        options: (
            Option<&dyn super::item_transfer::ItemWeightLookup>,
            Option<tokio::time::Instant>,
        ),
    ) -> Result<(RewardClaimMintOutcome, GrantNotice)> {
        let (weights, retry_until) = options;
        if weights.is_none() && candidate.request.item.container_capacity.is_some() {
            return Err(RewardClaimMintError::InvalidInput);
        }
        let recovery = authority
            .record_for(self)
            .map_err(|_| RewardClaimMintError::AuthorityRejected)?;
        let pass = self
            .charge_reward_claim_mint_work_unit(recovery.clone(), candidate, retry_until)
            .await?;
        let frozen = FrozenClaim::of(candidate);
        let node = node.clone();
        let mut weight_context = weights;

        pass.run_with_context(&mut weight_context, move |holder, deadline, weights| {
            Box::pin(async move {
                let mut tx = begin_type2_transaction(holder, deadline).await?;
                assert_recovery_fence(&mut tx, &recovery).await?;
                lock_admission_relations(&mut tx).await?;
                let command = frozen.request.command;
                lock_cause(&mut tx, command).await?;

                if let Some(row) = load_receipt(&mut tx, command).await? {
                    let stored: Vec<u8> = row.try_get("intent_binding")?;
                    if stored != frozen.intent_binding {
                        return Ok(Err(RewardClaimMintError::ConflictingCause));
                    }
                    let committed = decode_receipt(&row)?;
                    tx.commit(deadline).await?;
                    return Ok(Ok((
                        RewardClaimMintOutcome::AlreadyCommitted(committed),
                        GrantNotice::None,
                    )));
                }

                let Some(row) = load_reservation(&mut tx, command).await? else {
                    return Ok(Err(RewardClaimMintError::ConflictingCandidate));
                };
                if row.try_get::<bool, _>("retired")? {
                    return Ok(Err(RewardClaimMintError::ConflictingCandidate));
                }
                let stored: Vec<u8> = row.try_get("intent_binding")?;
                if stored != frozen.intent_binding {
                    return Ok(Err(RewardClaimMintError::ConflictingCause));
                }
                let reservation = decode_reservation(&row)?;
                if reservation.transaction_id != frozen.transaction_id
                    || reservation.event_id != frozen.event_id
                    || reservation.item_instance_id != frozen.item_instance_id
                    || reservation.occurred_at_unix_ms != frozen.occurred_at_unix_ms
                    || reservation.character_id != frozen.character_id
                {
                    return Ok(Err(RewardClaimMintError::ConflictingCandidate));
                }
                if !contents::reservation_matches(&row, &frozen.request, &reservation)?
                    || !additional::reservation_matches(&row, &frozen.request, &reservation)?
                {
                    return Ok(Err(RewardClaimMintError::ConflictingCandidate));
                }
                let identity_reused: bool = sqlx::query_scalar(
                    "SELECT EXISTS (SELECT 1 FROM game_reward_claim_mint_receipts \
                                         WHERE transaction_id = encode($1,'hex')::uuid \
                                            OR event_id = encode($2,'hex')::uuid \
                                            OR item_instance_id = encode($3,'hex')::uuid) \
                             OR EXISTS (SELECT 1 FROM game_item_audit_outbox \
                                         WHERE transaction_id = encode($1,'hex')::uuid \
                                            OR event_id = encode($2,'hex')::uuid) \
                             OR EXISTS (SELECT 1 FROM game_item_instances \
                                         WHERE item_instance_id = encode($3,'hex')::uuid \
                                            OR minted_transaction_id = encode($1,'hex')::uuid)",
                )
                .bind(frozen.transaction_id.as_slice())
                .bind(frozen.event_id.as_slice())
                .bind(frozen.item_instance_id.as_slice())
                .fetch_one(&mut **tx)
                .await?;
                if identity_reused {
                    return Ok(Err(RewardClaimMintError::ConflictingCandidate));
                }

                let (destination, granter) =
                    match admit(&mut tx, &node, &fence, &frozen.request, &reservation).await? {
                        Ok(admitted) => admitted,
                        Err(error) => return Ok(Err(error)),
                    };
                if let Some(weights) = *weights
                    && let Err(error) = contents::check_capacity(
                        &mut tx,
                        fence.character_id,
                        reservation.world_id,
                        &frozen.request,
                        weights,
                    )
                    .await?
                {
                    return Ok(Err(error));
                }
                let message = claim_message(&frozen, &reservation, &fence, destination);
                let tuple = tx.tuple();
                let envelope = match audit::encode_reward_claim_mint_event(
                    RewardClaimMintEventIdentity {
                        event_id: frozen.event_id,
                        transaction_id: frozen.transaction_id,
                        occurred_at_unix_ms: frozen.occurred_at_unix_ms,
                        channel_id: reservation.channel_id,
                        server_build_id: SERVER_BUILD_ID,
                    },
                    message,
                    tuple.tuple(),
                ) {
                    Ok(envelope) => envelope,
                    Err(error) => return Ok(Err(error.into())),
                };
                // With the token `admit` minted after the fence and the
                // `character_root` row lock in this transaction; an error
                // drops the whole transaction.
                let mut notice = GrantNotice::None;
                if let Some(achievement) = &frozen.request.achievement {
                    let grant = match achievement_grant(
                        achievement,
                        fence.character_id,
                        &frozen.request.claim,
                    ) {
                        Ok(grant) => grant,
                        Err(error) => return Ok(Err(error)),
                    };
                    match record_achievement_grant(&mut tx, granter, &grant).await? {
                        Ok(AchievementGrantOutcome::Granted(fact)) => {
                            if let Some(catalogue_len) = catalogue_len {
                                notice =
                                    granted_notice(&mut tx, fact.account_id, grant, catalogue_len)
                                        .await?;
                            }
                        }
                        Ok(_) => {}
                        Err(error) => return Ok(Err(error.into())),
                    }
                }
                let committed = apply_claim(
                    &mut tx,
                    &frozen,
                    &reservation,
                    destination,
                    &envelope,
                    tuple,
                )
                .await?;
                super::quest_state::collect_outcome::decide(
                    &mut tx,
                    &fence,
                    frozen.request.command,
                    super::quest_state::collect_outcome::CollectReceipt::RewardMint,
                )
                .await?;
                tx.commit(deadline).await?;
                Ok(Ok((RewardClaimMintOutcome::Committed(committed), notice)))
            })
        })
        .await?
    }

    /// Resolve a retained reward USE and retire any reservation without a mint receipt.
    pub async fn settle_reward_use_receipt(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        fence: CurrentCharacterItemFence,
        command: CommandRef,
    ) -> std::result::Result<bool, DurabilityError> {
        if command.game_session_id() != fence.game_session_id {
            return Err(DurabilityError::InvalidStoredState);
        }
        let recovery = authority
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        // The unknown COMMIT can retire the only holder before recovery starts.
        self.issue_ready_semantic_pass().await?.run(move |holder, deadline| Box::pin(async move {
            let mut tx = begin_semantic_transaction(holder, deadline).await?;
            assert_recovery_fence(&mut tx, &recovery).await?;
            // The uncertain COMMIT may still run: wait for this session's writers.
            lock_session_writers(&mut tx, command.game_session_id()).await?;
            lock_cause(&mut tx, command).await?;
            let character: Option<Vec<u8>> = sqlx::query_scalar(
                "SELECT uuid_send(character_id) FROM game_reward_claim_mint_receipts WHERE game_session_id=encode($1,'hex')::uuid AND command_id=$2::text::numeric")
                .bind(command.game_session_id().as_bytes().as_slice())
                .bind(command.command_id().get().to_string()).fetch_optional(&mut *tx).await?;
            if character.as_ref().is_some_and(|character| character != fence.character_id.as_bytes()) {
                return Err(DurabilityError::InvalidStoredState);
            }
            if character.is_none() {
                sqlx::query("UPDATE game_reward_claim_mint_reservations SET retired=true \
                    WHERE game_session_id=encode($1,'hex')::uuid AND command_id=$2::text::numeric \
                      AND character_id=encode($3,'hex')::uuid AND NOT retired")
                    .bind(command.game_session_id().as_bytes().as_slice())
                    .bind(command.command_id().get().to_string())
                    .bind(fence.character_id.as_bytes().as_slice())
                    .execute(&mut *tx).await?;
                commit_semantic_transaction(tx, deadline).await?;
            } else {
                commit_semantic_read(tx, deadline).await?;
            }
            Ok(character.is_some())
        })).await
    }

    /// Resolve an unknown outcome. The cause lock waits for any in-flight
    /// attempt, so `None` proves nothing committed for this CommandRef and the
    /// same candidate may be retried. Never reacquires session authority.
    pub async fn reconcile_reward_claim_mint(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        candidate: &mut RewardClaimMintCandidate,
    ) -> Result<Option<CommittedRewardClaimMint>> {
        self.reconcile_reward_claim_mint_with_deadline(authority, candidate, None)
            .await
    }

    /// Qualification recovery can wait for the holder without repeating the work-unit charge.
    pub async fn reconcile_reward_claim_mint_waiting(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        candidate: &mut RewardClaimMintCandidate,
        deadline: tokio::time::Instant,
    ) -> Result<Option<CommittedRewardClaimMint>> {
        self.reconcile_reward_claim_mint_with_deadline(authority, candidate, Some(deadline))
            .await
    }

    async fn reconcile_reward_claim_mint_with_deadline(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        candidate: &mut RewardClaimMintCandidate,
        deadline: Option<tokio::time::Instant>,
    ) -> Result<Option<CommittedRewardClaimMint>> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| RewardClaimMintError::AuthorityRejected)?;
        let pass = self
            .charge_reward_claim_mint_work_unit(recovery.clone(), candidate, deadline)
            .await?;
        let command = candidate.request.command;
        let binding = candidate.intent_binding;
        pass.run(move |holder, deadline| {
            Box::pin(async move {
                let mut tx = begin_semantic_transaction(holder, deadline).await?;
                assert_recovery_fence(&mut tx, &recovery).await?;
                lock_cause(&mut tx, command).await?;
                let Some(row) = load_receipt(&mut tx, command).await? else {
                    commit_semantic_read(tx, deadline).await?;
                    return Ok(Ok(None));
                };
                let stored: Vec<u8> = row.try_get("intent_binding")?;
                if stored != binding {
                    return Ok(Err(RewardClaimMintError::ConflictingCause));
                }
                let committed = decode_receipt(&row)?;
                commit_semantic_read(tx, deadline).await?;
                Ok(Ok(Some(committed)))
            })
        })
        .await?
    }
}

/// The notice of a `Granted` grant: the account's fact keys, read in the
/// granting transaction after the insert. Read-only and bounded at
/// `catalogue_len + 1` rows; more than `catalogue_len` is
/// [`GrantNotice::Unknown`].
async fn granted_notice(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    account_id: [u8; 16],
    grant: AchievementGrantRequest,
    catalogue_len: usize,
) -> std::result::Result<GrantNotice, DurabilityError> {
    let limit = i64::try_from(catalogue_len.saturating_add(1)).unwrap_or(i64::MAX);
    let account_fact_keys: Vec<String> = sqlx::query_scalar(
        "SELECT achievement_key FROM game_account_achievements \
          WHERE account_id = encode($1,'hex')::uuid ORDER BY achievement_key LIMIT $2",
    )
    .bind(account_id.as_slice())
    .bind(limit)
    .fetch_all(&mut **tx)
    .await?;
    if account_fact_keys.len() > catalogue_len {
        return Ok(GrantNotice::Unknown);
    }
    Ok(GrantNotice::Granted(GrantedAchievementNotice {
        achievement_key: grant.achievement_key,
        account_fact_keys,
    }))
}

/// Witness that [`admit`] found the complete current item fence in its
/// transaction. Its private field keeps construction in this module, so
/// [`FencedGrantingCharacter::after_fence`] is reachable only from `admit`.
pub(super) struct RewardClaimFenceChecked(());

/// The complete current fence (shared with B3-1 TRANSFER, ending with the
/// `character_root` row lock), the claim state, the authoritative backpack
/// before-state and the D92 placement. Writes no row. Returns the
/// destination and the achievement grant token of this transaction (reading
/// its id assigns the transaction one).
async fn admit(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    node: &NodeIncarnationProof,
    fence: &CurrentCharacterItemFence,
    request: &RewardClaimMintRequest,
    reservation: &Reservation,
) -> Pass<(ContainerEntryPosition, FencedGrantingCharacter)> {
    if !character_item_fence_is_current(
        tx,
        node,
        fence,
        request.command,
        reservation.character_id,
        reservation.world_id,
        reservation.channel_id,
    )
    .await?
    {
        return Ok(Err(RewardClaimMintError::AuthorityRejected));
    }
    let granter =
        FencedGrantingCharacter::after_fence(tx, fence.character_id, RewardClaimFenceChecked(()))
            .await?;
    if !kill_gate::permits(tx, fence.character_id, &request.claim.production_key).await? {
        return Ok(Err(RewardClaimMintError::Refused(
            RewardClaimRefusal::AlreadyClaimed,
        )));
    }
    if whisper_moss::is_replacement(&request.claim.production_key)
        && !whisper_moss::permits(tx, fence.character_id, &reservation.world_id, request).await?
    {
        return Ok(Err(RewardClaimMintError::Refused(
            RewardClaimRefusal::AlreadyClaimed,
        )));
    }
    // A once marker predating the cooldown policy derives its first window
    // from the original mint time. Subsequent claims use the stored deadline.
    let already_claimed: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM game_reward_claims \
                         WHERE character_id = encode($1,'hex')::uuid \
                           AND claim_family = $2 AND claim_production_key = $3 \
                           AND ($4::bigint IS NULL OR \
                             COALESCE(next_allowed_at, claimed_at + $4) > \
                             floor(extract(epoch FROM statement_timestamp())*1000)::bigint))",
    )
    .bind(fence.character_id.as_bytes().as_slice())
    .bind(&request.claim.family)
    .bind(&request.claim.production_key)
    .bind(cooldown_ms(request))
    .fetch_one(&mut **tx)
    .await?;
    // §17.2: a pending MINT of this claim under another CommandRef. It is
    // pending while it has no receipt, its RL-08 budget is not exhausted and
    // its GameSession is not terminal: only then can it still commit. The
    // EXCLUSIVE locks of `lock_admission_relations`, taken by every freeze and
    // commit pass before `admit`, serialize this read with every other
    // admission, so a reservation inserted by a concurrent freeze is visible.
    let claim_pending: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM game_reward_claim_mint_reservations r \
                          JOIN game_durability_reconnect_sessions s \
                            ON s.game_session_id = r.game_session_id \
                           AND s.session_state IN (1, 2) \
                         WHERE r.character_id = encode($1,'hex')::uuid \
                           AND r.claim_family = $2 AND r.claim_production_key = $3 \
                           AND NOT (r.game_session_id = encode($4,'hex')::uuid \
                                    AND r.command_id = $5::text::numeric(20,0)) \
                           AND NOT r.retired AND r.work_units_used < $6 \
                           AND NOT EXISTS (SELECT 1 FROM game_reward_claim_mint_receipts c \
                                            WHERE c.game_session_id = r.game_session_id \
                                              AND c.command_id = r.command_id))",
    )
    .bind(fence.character_id.as_bytes().as_slice())
    .bind(&request.claim.family)
    .bind(&request.claim.production_key)
    .bind(request.command.game_session_id().as_bytes().as_slice())
    .bind(request.command.command_id().get().to_string())
    .bind(i16::from(RL08_RETRY_WORK_UNITS_MAX))
    .fetch_one(&mut **tx)
    .await?;
    let slot = load_slot(tx, fence.character_id).await?;
    let entries = match slot.as_ref() {
        Some(slot) => load_entries(tx, slot.item_instance_id).await?,
        None => Vec::new(),
    };
    let destination = match plan_reward_claim_mint(&RewardPlanInput {
        item: &request.item,
        quantity: request.quantity,
        backpack: &request.backpack,
        already_claimed,
        claim_pending,
        slot: slot.as_ref(),
        entries: &entries,
    }) {
        Ok(destination) => destination,
        Err(refusal) => return Ok(Err(RewardClaimMintError::Refused(refusal))),
    };
    let count = entries
        .len()
        .checked_add(1)
        .and_then(|n| n.checked_add(request.additional_items.len()));
    if count.is_none_or(|n| n > request.backpack.container_capacity.unwrap_or(0) as usize)
        || destination
            .placement_ordinal
            .checked_add(request.additional_items.len() as u64)
            .is_none()
    {
        return Ok(Err(RewardClaimMintError::Refused(
            RewardClaimRefusal::MainBackpackFull,
        )));
    }
    // QUEST-STATE-0 §5.4: the open obligations, read under the `character_root`
    // row lock that every quest writer and every claim takes.
    if request.quest_transition.is_some() {
        let open: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_character_quest_obligations \
              WHERE character_id = encode($1,'hex')::uuid \
                AND state IN ('PENDING', 'WAITING_MIGRATION')",
        )
        .bind(fence.character_id.as_bytes().as_slice())
        .fetch_one(&mut **tx)
        .await?;
        if usize::try_from(open).unwrap_or(usize::MAX) >= QUESTSTATE0_RL_07 {
            return Ok(Err(RewardClaimMintError::Refused(
                RewardClaimRefusal::ObligationsFull,
            )));
        }
    }
    Ok(Ok((destination, granter)))
}

/// The complete typed after-state evidence of the admitted claim.
fn claim_message(
    frozen: &FrozenClaim,
    reservation: &Reservation,
    fence: &CurrentCharacterItemFence,
    destination: impl Into<ClaimDestination>,
) -> OneItemRewardClaimMintV1 {
    let destination = destination.into();
    let request = &frozen.request;
    OneItemRewardClaimMintV1 {
        after: Some(OneItemStateV1 {
            item_instance_id: frozen.item_instance_id.to_vec(),
            world_id: reservation.world_id.to_vec(),
            definition: Some(definition_message(&request.item.definition)),
            quantity: request.quantity,
            lifecycle: ITEM_LIFECYCLE_LIVE,
            key_number: request.key_number.map_or(0, u32::from),
        }),
        destination: Some(OneItemInventoryV1 {
            character_id: fence.character_id.as_bytes().to_vec(),
            expected_session_generation: fence.connection_generation.get(),
            expected_game_session_id: fence.game_session_id.as_bytes().to_vec(),
            expected_character_lease_generation: fence.character_lease_generation,
            container_entry: destination.entry().map(entry_message),
            equipment_container_slot: false,
        }),
        source: Some(OneItemRewardClaimCauseV1 {
            typed_cause: REWARD_CLAIM_MINT_TYPED_CAUSE.into(),
            content_revision: request.content_revision.clone(),
            ruleset_revision: request.ruleset_revision.clone(),
            sim_revision: request.sim_revision.clone(),
            command_ref: Some(OneItemCommandRefV1 {
                game_session_id: request.command.game_session_id().as_bytes().to_vec(),
                command_id: request.command.command_id().get(),
            }),
            reward_claim: Some(definition_message(&request.claim)),
            boss_reward: None,
        }),
        before_semantically_absent: true,
        belt: destination.revision().is_some(),
        inbox: None,
    }
}

/// Apply the item, its backpack entry, the audit event, the RewardClaim and
/// the receipt; the deferred guards prove they commit together.
async fn apply_claim(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    frozen: &FrozenClaim,
    reservation: &Reservation,
    destination: impl Into<ClaimDestination>,
    envelope: &[u8],
    tuple: SelectedType2Tuple,
) -> std::result::Result<CommittedRewardClaimMint, DurabilityError> {
    let destination = destination.into();
    let request = &frozen.request;
    let tx_id = frozen.transaction_id.as_slice();
    let item_id = frozen.item_instance_id.as_slice();
    sqlx::query(
        "INSERT INTO game_item_instances(item_instance_id, world_id, definition_family, \
           definition_production_key, definition_revision_ref, quantity, lifecycle, \
           minted_transaction_id) \
         VALUES (encode($1,'hex')::uuid, encode($2,'hex')::uuid, $3, $4, $5, $6, 1, \
           encode($7,'hex')::uuid)",
    )
    .bind(item_id)
    .bind(reservation.world_id.as_slice())
    .bind(&request.item.definition.family)
    .bind(&request.item.definition.production_key)
    .bind(&request.item.definition.revision_ref)
    .bind(i64::from(request.quantity))
    .bind(tx_id)
    .execute(&mut **tx)
    .await?;
    match destination {
        ClaimDestination::Belt { revision_before } => {
            belt::place(tx, frozen, reservation, revision_before).await?
        }
        ClaimDestination::Backpack(destination) => {
            sqlx::query(
                "INSERT INTO game_item_container_entries(item_instance_id, world_id, character_id, \
           parent_item_instance_id, placement_ordinal, placed_transaction_id) \
         VALUES (encode($1,'hex')::uuid, encode($2,'hex')::uuid, encode($3,'hex')::uuid, \
           encode($4,'hex')::uuid, $5::text::numeric(20,0), encode($6,'hex')::uuid)",
            )
            .bind(item_id)
            .bind(reservation.world_id.as_slice())
            .bind(frozen.character_id.as_bytes().as_slice())
            .bind(destination.parent_item_instance_id.as_slice())
            .bind(destination.placement_ordinal.to_string())
            .bind(tx_id)
            .execute(&mut **tx)
            .await?;
        }
    }
    sqlx::query(
        "INSERT INTO game_item_audit_outbox(event_id, transaction_id, transaction_ordinal, \
           transaction_count, event_type_id, schema_revision, retention_profile_id, \
           item_instance_id, occurred_at, expires_at, envelope, envelope_sha256, \
           publication_state) \
         VALUES (encode($1,'hex')::uuid, encode($2,'hex')::uuid, 1, 1, $3, $4, $5, \
           encode($6,'hex')::uuid, $7, $7 + $8, $9, sha256($9), 1)",
    )
    .bind(frozen.event_id.as_slice())
    .bind(tx_id)
    .bind(EVENT_TYPE_ID)
    .bind(i64::from(tuple.schema_revision()))
    .bind(tuple.retention_profile_id())
    .bind(item_id)
    .bind(frozen.occurred_at_unix_ms)
    .bind(mint_audit::AUDIT_RETENTION_P90D_MS)
    .bind(envelope)
    .execute(&mut **tx)
    .await?;
    let committed_at: i64 =
        sqlx::query_scalar("SELECT floor(extract(epoch FROM statement_timestamp())*1000)::bigint")
            .fetch_one(&mut **tx)
            .await?;
    sqlx::query(
        "INSERT INTO game_reward_claims(character_id, claim_family, claim_production_key, \
           claim_revision_ref, next_allowed_at, claimed_transaction_id, claimed_at) \
         VALUES (encode($1,'hex')::uuid, $2, $3, $4, $6::bigint + $7::bigint, encode($5,'hex')::uuid, $6) \
         ON CONFLICT (character_id, claim_family, claim_production_key) DO UPDATE SET \
           claim_revision_ref = EXCLUDED.claim_revision_ref, next_allowed_at = EXCLUDED.next_allowed_at, \
           claimed_transaction_id = EXCLUDED.claimed_transaction_id, claimed_at = EXCLUDED.claimed_at",
    )
    .bind(frozen.character_id.as_bytes().as_slice())
    .bind(&request.claim.family)
    .bind(&request.claim.production_key)
    .bind(&request.claim.revision_ref)
    .bind(tx_id)
    .bind(committed_at)
    .bind(cooldown_ms(request))
    .execute(&mut **tx)
    .await?;
    let envelope_sha256: [u8; 32] = Sha256::digest(envelope).into();
    let command = request.command;
    sqlx::query(
        "INSERT INTO game_reward_claim_mint_receipts(game_session_id, command_id, \
           character_id, claim_family, claim_production_key, claim_revision_ref, \
           intent_binding, transaction_id, event_id, item_instance_id, quantity, \
           destination_parent_item_instance_id, destination_ordinal, occurred_at, \
           envelope_sha256, committed_at, contents_capacity, contents_plan, root_text, fluid_plan, charges_plan, backpack_outputs, additional_capacity, additional_plan, belt_revision_before) \
         VALUES (encode($1,'hex')::uuid, $2::text::numeric(20,0), encode($3,'hex')::uuid, \
           $4, $5, $6, $7, encode($8,'hex')::uuid, encode($9,'hex')::uuid, \
           encode($10,'hex')::uuid, $11, encode($12,'hex')::uuid, $13::text::numeric(20,0), \
           $14, $15, $16, $17, $18, $19, $20, $21, $22, $23, $24, $25::text::numeric)",
    )
    .bind(command.game_session_id().as_bytes().as_slice())
    .bind(command.command_id().get().to_string())
    .bind(frozen.character_id.as_bytes().as_slice())
    .bind(&request.claim.family)
    .bind(&request.claim.production_key)
    .bind(&request.claim.revision_ref)
    .bind(frozen.intent_binding.as_slice())
    .bind(tx_id)
    .bind(frozen.event_id.as_slice())
    .bind(item_id)
    .bind(i64::from(request.quantity))
    .bind(destination.entry().map(|entry| entry.parent_item_instance_id.to_vec()))
    .bind(destination.entry().map(|entry| entry.placement_ordinal.to_string()))
    .bind(frozen.occurred_at_unix_ms)
    .bind(envelope_sha256.as_slice())
    .bind(committed_at)
    .bind(contents::capacity(request))
    .bind(sqlx::types::Json(contents::plan(request, reservation)))
    .bind(&request.root_text)
    .bind(sqlx::types::Json(fluid::plan(request)))
    .bind(sqlx::types::Json(charges::plan(request)))
    .bind(request.backpack_outputs)
    .bind(additional::capacity(request))
    .bind(sqlx::types::Json(additional::plan(request, reservation)))
    .bind(destination.revision().map(|revision| revision.to_string()))
    .execute(&mut **tx)
    .await?;
    if let Some(number) = request.key_number {
        sqlx::query(
            "INSERT INTO game_item_keys(item_instance_id, key_number, minted_transaction_id) \
             VALUES (encode($1,'hex')::uuid, $2, encode($3,'hex')::uuid)",
        )
        .bind(item_id)
        .bind(i32::from(number))
        .bind(tx_id)
        .execute(&mut **tx)
        .await?;
    }
    if let Some(transition) = &request.quest_transition {
        sqlx::query(
            "INSERT INTO game_character_quest_obligations(claim_game_session_id, \
               claim_command_id, character_id, transition_key, state, result_code, \
               created_at, updated_at) \
             VALUES (encode($1,'hex')::uuid, $2::text::numeric(20,0), \
               encode($3,'hex')::uuid, $4, 'PENDING', NULL, $5, $5)",
        )
        .bind(command.game_session_id().as_bytes().as_slice())
        .bind(command.command_id().get().to_string())
        .bind(frozen.character_id.as_bytes().as_slice())
        .bind(transition)
        .bind(committed_at)
        .execute(&mut **tx)
        .await?;
    }
    if let Some(text) = &request.root_text {
        super::item_text::initialize_authored_reward_text(
            tx,
            frozen.item_instance_id,
            frozen.transaction_id,
            text,
            frozen.occurred_at_unix_ms,
        )
        .await?;
    }
    contents::apply(tx, frozen, reservation, envelope, tuple).await?;
    fluid::apply(tx, frozen, reservation).await?;
    charges::apply(tx, frozen, reservation).await?;
    if let Some(entry) = destination.entry() {
        additional::apply(tx, frozen, reservation, envelope, tuple, entry).await?;
    }
    Ok(CommittedRewardClaimMint {
        transaction_id: frozen.transaction_id,
        event_id: frozen.event_id,
        item_instance_id: frozen.item_instance_id,
        occurred_at_unix_ms: frozen.occurred_at_unix_ms,
        envelope_sha256,
        quantity: request.quantity,
        destination,
    })
}

pub(super) async fn lock_cause(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    command: CommandRef,
) -> std::result::Result<(), DurabilityError> {
    let mut key = Vec::with_capacity(24);
    key.extend_from_slice(command.game_session_id().as_bytes());
    key.extend_from_slice(&command.command_id().get().to_be_bytes());
    sqlx::query(
        "SELECT pg_advisory_xact_lock(hashtextextended(\
         'oteryn:reward-claim-mint:' || encode($1, 'hex'), 0))",
    )
    .bind(key.as_slice())
    .execute(&mut **tx)
    .await?;
    Ok(())
}

async fn load_reservation(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    command: CommandRef,
) -> std::result::Result<Option<sqlx::postgres::PgRow>, DurabilityError> {
    Ok(sqlx::query(
        "SELECT intent_binding, claim_production_key, character_id::text, world_id::text, channel_id::text, \
                transaction_id::text, event_id::text, item_instance_id::text, occurred_at, \
                work_units_used, retired, contents_capacity, contents_plan, root_text, fluid_plan, charges_plan, backpack_outputs, additional_capacity, additional_plan \
           FROM game_reward_claim_mint_reservations \
          WHERE game_session_id = encode($1,'hex')::uuid \
            AND command_id = $2::text::numeric(20,0)",
    )
    .bind(command.game_session_id().as_bytes().as_slice())
    .bind(command.command_id().get().to_string())
    .fetch_optional(&mut **tx)
    .await?)
}

fn decode_reservation(
    row: &sqlx::postgres::PgRow,
) -> std::result::Result<Reservation, DurabilityError> {
    let invalid = |_| DurabilityError::InvalidStoredState;
    Ok(Reservation {
        character_id: CharacterId::from_bytes(uuid_text(row.try_get("character_id")?)?)
            .map_err(|_| DurabilityError::InvalidStoredState)?,
        world_id: uuid_text(row.try_get("world_id")?)?,
        channel_id: uuid_text(row.try_get("channel_id")?)?,
        transaction_id: uuid_text(row.try_get("transaction_id")?)?,
        event_id: uuid_text(row.try_get("event_id")?)?,
        item_instance_id: uuid_text(row.try_get("item_instance_id")?)?,
        occurred_at_unix_ms: row.try_get("occurred_at")?,
        work_units_used: u8::try_from(row.try_get::<i16, _>("work_units_used")?)
            .map_err(invalid)?,
    })
}

async fn insert_reservation(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    request: &RewardClaimMintRequest,
    intent_binding: &[u8; 33],
    reservation: &Reservation,
) -> std::result::Result<(), DurabilityError> {
    sqlx::query(
        "INSERT INTO game_reward_claim_mint_reservations(game_session_id, command_id, \
           character_id, world_id, channel_id, claim_family, claim_production_key, \
           claim_revision_ref, intent_binding, transaction_id, event_id, item_instance_id, \
           occurred_at, work_units_used, reserved_at, contents_capacity, contents_plan, root_text, fluid_plan, charges_plan, backpack_outputs, additional_capacity, additional_plan) \
         VALUES (encode($1,'hex')::uuid, $2::text::numeric(20,0), encode($3,'hex')::uuid, \
           encode($4,'hex')::uuid, encode($5,'hex')::uuid, $6, $7, $8, $9, \
           encode($10,'hex')::uuid, encode($11,'hex')::uuid, encode($12,'hex')::uuid, $13, 0, \
           floor(extract(epoch FROM statement_timestamp())*1000)::bigint, $14, $15, $16, $17, $18, $19, $20, $21)",
    )
    .bind(request.command.game_session_id().as_bytes().as_slice())
    .bind(request.command.command_id().get().to_string())
    .bind(reservation.character_id.as_bytes().as_slice())
    .bind(reservation.world_id.as_slice())
    .bind(reservation.channel_id.as_slice())
    .bind(&request.claim.family)
    .bind(&request.claim.production_key)
    .bind(&request.claim.revision_ref)
    .bind(intent_binding.as_slice())
    .bind(reservation.transaction_id.as_slice())
    .bind(reservation.event_id.as_slice())
    .bind(reservation.item_instance_id.as_slice())
    .bind(reservation.occurred_at_unix_ms)
    .bind(contents::capacity(request))
    .bind(sqlx::types::Json(contents::plan(request, reservation)))
    .bind(&request.root_text)
    .bind(sqlx::types::Json(fluid::plan(request)))
    .bind(sqlx::types::Json(charges::plan(request)))
    .bind(request.backpack_outputs)
    .bind(additional::capacity(request))
    .bind(sqlx::types::Json(additional::plan(request, reservation)))
    .execute(&mut **tx)
    .await?;
    Ok(())
}

async fn load_receipt(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    command: CommandRef,
) -> std::result::Result<Option<sqlx::postgres::PgRow>, DurabilityError> {
    Ok(sqlx::query(
        "SELECT intent_binding, transaction_id::text, event_id::text, \
                character_id::text, claim_family, claim_production_key, claim_revision_ref, \
                item_instance_id::text, quantity, destination_parent_item_instance_id::text, \
                destination_ordinal::text, belt_revision_before::text, occurred_at, envelope_sha256 \
           FROM game_reward_claim_mint_receipts \
          WHERE game_session_id = encode($1,'hex')::uuid \
            AND command_id = $2::text::numeric(20,0)",
    )
    .bind(command.game_session_id().as_bytes().as_slice())
    .bind(command.command_id().get().to_string())
    .fetch_optional(&mut **tx)
    .await?)
}

fn decode_receipt(
    row: &sqlx::postgres::PgRow,
) -> std::result::Result<CommittedRewardClaimMint, DurabilityError> {
    let digest: Vec<u8> = row.try_get("envelope_sha256")?;
    Ok(CommittedRewardClaimMint {
        transaction_id: uuid_text(row.try_get("transaction_id")?)?,
        event_id: uuid_text(row.try_get("event_id")?)?,
        item_instance_id: uuid_text(row.try_get("item_instance_id")?)?,
        occurred_at_unix_ms: row.try_get("occurred_at")?,
        envelope_sha256: digest
            .try_into()
            .map_err(|_| DurabilityError::InvalidStoredState)?,
        quantity: u32::try_from(row.try_get::<i64, _>("quantity")?)
            .map_err(|_| DurabilityError::InvalidStoredState)?,
        destination: if let Some(revision) =
            row.try_get::<Option<String>, _>("belt_revision_before")?
        {
            ClaimDestination::Belt {
                revision_before: revision
                    .parse()
                    .map_err(|_| DurabilityError::InvalidStoredState)?,
            }
        } else {
            ClaimDestination::Backpack(ContainerEntryPosition {
                parent_item_instance_id: uuid_text(
                    row.try_get("destination_parent_item_instance_id")?,
                )?,
                placement_ordinal: row
                    .try_get::<String, _>("destination_ordinal")?
                    .parse()
                    .map_err(|_| DurabilityError::InvalidStoredState)?,
            })
        },
    })
}

fn cooldown_ms(request: &RewardClaimMintRequest) -> Option<i64> {
    cooldown_interval_ms(request.cooldown_hours)
}

fn cooldown_interval_ms(hours: Option<std::num::NonZeroU16>) -> Option<i64> {
    hours.map(|hours| i64::from(hours.get()) * 3_600_000)
}

fn validate_request(request: &RewardClaimMintRequest) -> Result<()> {
    mint_audit::check_technical_text(&request.claim.family)?;
    mint_audit::check_content_key(&request.claim.production_key)?;
    mint_audit::check_content_key(&request.claim.revision_ref)?;
    mint_audit::check_content_key(&request.source_placement)?;
    validate_facts(&request.item).map_err(from_transfer_input)?;
    validate_facts(&request.backpack).map_err(from_transfer_input)?;
    if request.quantity == 0
        || (request.backpack_outputs && !request.additional_items.is_empty())
        || (request.cooldown_hours.is_some()
            && (request.quest_transition.is_some() || request.achievement.is_some()
                || whisper_moss::is_original(request)))
    {
        return Err(RewardClaimMintError::InvalidInput);
    }
    for revision in [
        &request.content_revision,
        &request.ruleset_revision,
        &request.sim_revision,
    ] {
        mint_audit::check_content_key(revision)?;
    }
    if let Some(achievement) = &request.achievement {
        let revision_ok = match &achievement.catalogue {
            AchievementCatalogueLookup::Earnable { revision } => valid_revision(revision),
            AchievementCatalogueLookup::Retired | AchievementCatalogueLookup::Absent => true,
        };
        if !valid_key(&achievement.key) || !revision_ok {
            return Err(RewardClaimMintError::InvalidInput);
        }
        if achievement.catalogue == AchievementCatalogueLookup::Absent {
            return Err(RewardClaimMintError::UnknownAchievement);
        }
    }
    if request
        .quest_transition
        .as_deref()
        .is_some_and(|key| !valid_quest_key(key))
    {
        return Err(RewardClaimMintError::InvalidInput);
    }
    // A key is one non-stackable, non-container item with a number in 1..=65,535
    // (`WORLDINT0-RL-10`).
    if request.key_number.is_some_and(|number| {
        number == 0
            || request.quantity != 1
            || request.item.stack != ItemStackClass::NonStackable
            || request.item.container_capacity.is_some()
    }) {
        return Err(RewardClaimMintError::InvalidInput);
    }
    if request.root_text.as_deref().is_some_and(|text| {
        !super::item_text::valid_authored_reward_text(text)
            || request.quantity != 1
            || request.item.stack != ItemStackClass::NonStackable
            || request.item.container_capacity.is_some()
            || request.key_number.is_some()
            || !request.contents.is_empty()
    }) {
        return Err(RewardClaimMintError::InvalidInput);
    }
    contents::validate(request)?;
    fluid::validate(request)?;
    charges::validate(request)?;
    additional::validate(request)?;
    Ok(())
}

/// The grant request of the chest's achievement. Its source event is the
/// claim: the Character's id and a SHA-256 over the claim family and
/// production key (the RewardClaim's unique key), 48 bytes.
fn achievement_grant(
    achievement: &RewardClaimAchievement,
    character_id: CharacterId,
    claim: &TypedDefinitionRef,
) -> Result<AchievementGrantRequest> {
    let mut claim_key = Vec::new();
    push_text(&mut claim_key, claim.family.as_bytes()).map_err(from_transfer_input)?;
    push_text(&mut claim_key, claim.production_key.as_bytes()).map_err(from_transfer_input)?;
    let mut event_id = character_id.as_bytes().to_vec();
    event_id.extend_from_slice(&Sha256::digest(&claim_key));
    Ok(AchievementGrantRequest {
        achievement_key: achievement.key.clone(),
        catalogue: achievement.catalogue.clone(),
        source: AchievementSourceEvent {
            kind: ACHIEVEMENT_SOURCE_KIND.into(),
            event_id,
        },
    })
}

/// Version byte plus SHA-256 over the complete intent: the CommandRef, the
/// fenced Character, the claim, its source placement, the reward item facts
/// and quantity, the backpack facts, the interpretation revisions and, only
/// when the chest has one, its achievement and catalogue lookup, its quest
/// transition and its key number (so a claim without them keeps its binding). The connection
/// generation is not part of the intent (DUR-03 §31).
fn intent_binding(request: &RewardClaimMintRequest, character_id: CharacterId) -> Result<[u8; 33]> {
    let mut canonical = Vec::new();
    canonical.extend_from_slice(request.command.game_session_id().as_bytes());
    canonical.extend_from_slice(&request.command.command_id().get().to_be_bytes());
    canonical.extend_from_slice(character_id.as_bytes());
    for part in [
        &request.claim.family,
        &request.claim.production_key,
        &request.claim.revision_ref,
        &request.source_placement,
    ] {
        push_text(&mut canonical, part.as_bytes()).map_err(from_transfer_input)?;
    }
    push_facts(&mut canonical, &request.item).map_err(from_transfer_input)?;
    canonical.extend_from_slice(&request.quantity.to_be_bytes());
    push_facts(&mut canonical, &request.backpack).map_err(from_transfer_input)?;
    for revision in [
        &request.content_revision,
        &request.ruleset_revision,
        &request.sim_revision,
    ] {
        push_text(&mut canonical, revision.as_bytes()).map_err(from_transfer_input)?;
    }
    if let Some(achievement) = &request.achievement {
        canonical.push(1);
        push_text(&mut canonical, achievement.key.as_bytes()).map_err(from_transfer_input)?;
        match &achievement.catalogue {
            AchievementCatalogueLookup::Earnable { revision } => {
                canonical.push(1);
                push_text(&mut canonical, revision.as_bytes()).map_err(from_transfer_input)?;
            }
            AchievementCatalogueLookup::Retired => canonical.push(2),
            AchievementCatalogueLookup::Absent => canonical.push(3),
        }
    }
    // A tag no achievement section starts with: the encoding stays unambiguous.
    if let Some(transition) = &request.quest_transition {
        canonical.push(QUEST_TRANSITION_TAG);
        push_text(&mut canonical, transition.as_bytes()).map_err(from_transfer_input)?;
    }
    if let Some(number) = request.key_number {
        canonical.push(KEY_NUMBER_TAG);
        canonical.extend_from_slice(&number.to_be_bytes());
    }
    if !request.contents.is_empty() {
        canonical.push(CONTENTS_TAG);
        canonical.extend_from_slice(&(request.contents.len() as u32).to_be_bytes());
        for child in &request.contents {
            push_facts(&mut canonical, &child.item).map_err(from_transfer_input)?;
            canonical.extend_from_slice(&child.quantity.to_be_bytes());
            canonical.extend_from_slice(&child.key_number.unwrap_or(0).to_be_bytes());
            if let Some(text) = &child.text {
                canonical.push(0x54);
                push_text(&mut canonical, text.as_bytes()).map_err(from_transfer_input)?;
            }
        }
    }
    // Preserve main's already-published child-fluid intent encoding.
    if !request.additional_items.is_empty() {
        canonical.push(0x53);
        canonical.extend_from_slice(&(request.additional_items.len() as u32).to_be_bytes());
        for item in &request.additional_items {
            push_facts(&mut canonical, &item.item).map_err(from_transfer_input)?;
            canonical.extend_from_slice(&item.quantity.to_be_bytes());
            canonical.extend_from_slice(&item.key_number.unwrap_or(0).to_be_bytes());
            if let Some(text) = &item.text {
                canonical.push(0x54);
                push_text(&mut canonical, text.as_bytes()).map_err(from_transfer_input)?;
            }
        }
    }
    if request
        .contents
        .iter()
        .any(|child| child.fluid_subtype.is_some())
    {
        canonical.push(0x46);
        for (index, child) in request.contents.iter().enumerate() {
            if let Some(fluid) = child.fluid_subtype {
                canonical.extend_from_slice(&(index as u32 + 1).to_be_bytes());
                canonical.push(fluid);
            }
        }
    }
    if request.backpack_outputs {
        canonical.push(0x42);
    }
    if let Some(text) = &request.root_text {
        canonical.push(0x54);
        push_text(&mut canonical, text.as_bytes()).map_err(from_transfer_input)?;
    }
    let fluid_plan = fluid::plan(request);
    if request.root_fluid_subtype.is_some()
        && fluid_plan.as_array().is_some_and(|plan| !plan.is_empty())
    {
        canonical.push(0x46);
        push_text(&mut canonical, fluid_plan.to_string().as_bytes())
            .map_err(from_transfer_input)?;
    }
    let charges_plan = charges::plan(request);
    if charges_plan.as_array().is_some_and(|plan| !plan.is_empty()) {
        canonical.push(0x48);
        push_text(&mut canonical, charges_plan.to_string().as_bytes())
            .map_err(from_transfer_input)?;
    }
    if let Some(hours) = request.cooldown_hours {
        canonical.push(0x57);
        canonical.extend_from_slice(&hours.get().to_be_bytes());
    }
    let mut out = [0_u8; 33];
    out[0] = INTENT_BINDING_VERSION;
    out[1..].copy_from_slice(&Sha256::digest(&canonical));
    Ok(out)
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn a_busy_reward_claim_fails_at_once_where_holder_waits_are_forbidden() -> std::io::Result<()> {
        use crate::durability::spell_owner_commit::SpellLane;
        use crate::foundation::{ChannelId, WorldId};
        use std::cell::Cell;

        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()?;
        runtime.block_on(async {
            let _root = DurabilityRoot::connect_test_runtime("postgres://x@127.0.0.1:1/unused")
                .map_err(std::io::Error::other)?;
            let identity = |seed| {
                [
                    seed, 2, 3, 4, 5, 6, 0x70, 8, 0x80, 10, 11, 12, 13, 14, 15, seed,
                ]
            };
            let lane = SpellLane::new(
                WorldId::decode(&identity(1)).map_err(std::io::Error::other)?,
                ChannelId::decode(&identity(2)).map_err(std::io::Error::other)?,
            );
            let _permit = lane
                .try_acquire_unparked()
                .ok_or_else(|| std::io::Error::other("free spell lane"))?;
            let attempts = Cell::new(0_u32);
            let result = reward_claim_pass_with(
                Some(tokio::time::Instant::now() + std::time::Duration::from_millis(300)),
                || {
                    attempts.set(attempts.get() + 1);
                    Err::<(), _>(DurabilityError::RootNotReady)
                },
                |_, _| async {},
            )
            .await;
            assert!(matches!(result, Err(DurabilityError::RootNotReady)));
            assert_eq!(attempts.get(), 1);
            Ok(())
        })
    }

    fn id(seed: u8) -> [u8; 16] {
        [
            seed, 2, 3, 4, 5, 6, 0x70, 8, 0x80, 10, 11, 12, 13, 14, 15, seed,
        ]
    }

    fn definition(key: &str) -> TypedDefinitionRef {
        TypedDefinitionRef {
            family: "Item".into(),
            production_key: key.into(),
            revision_ref: "definition-r1".into(),
        }
    }

    fn facts(key: &str, stack: ItemStackClass) -> ItemDefinitionFacts {
        ItemDefinitionFacts {
            weight: None,
            definition: definition(key),
            stack,
            container_capacity: None,
            container_slot_equip_pattern: false,
        }
    }

    fn backpack_facts(capacity: u32) -> ItemDefinitionFacts {
        ItemDefinitionFacts {
            weight: None,
            definition: definition("fixture:b3.backpack"),
            stack: ItemStackClass::NonStackable,
            container_capacity: Some(capacity),
            container_slot_equip_pattern: true,
        }
    }

    const COIN: ItemStackClass = ItemStackClass::Stackable {
        proven_maximum: None,
    };

    fn entry(seed: u8, key: &str, quantity: u32, ordinal: u64) -> BackpackEntry {
        BackpackEntry {
            item: InventoryItem {
                item_instance_id: id(seed),
                definition: definition(key),
                quantity,
            },
            placement_ordinal: ordinal,
        }
    }

    fn plan(
        item: &ItemDefinitionFacts,
        quantity: u32,
        claimed: bool,
        entries: &[BackpackEntry],
        capacity: u32,
    ) -> std::result::Result<ContainerEntryPosition, RewardClaimRefusal> {
        plan_with(item, quantity, claimed, false, entries, capacity)
    }

    fn plan_with(
        item: &ItemDefinitionFacts,
        quantity: u32,
        claimed: bool,
        pending: bool,
        entries: &[BackpackEntry],
        capacity: u32,
    ) -> std::result::Result<ContainerEntryPosition, RewardClaimRefusal> {
        let slot = InventoryItem {
            item_instance_id: id(1),
            definition: definition("fixture:b3.backpack"),
            quantity: 1,
        };
        let backpack = backpack_facts(capacity);
        plan_reward_claim_mint(&RewardPlanInput {
            item,
            quantity,
            backpack: &backpack,
            already_claimed: claimed,
            claim_pending: pending,
            slot: Some(&slot),
            entries,
        })
    }

    #[test]
    fn a_new_entry_takes_the_highest_ordinal_plus_one_and_never_merges() {
        let coin = facts("fixture:b3.coin", COIN);
        // A compatible coin stack with room exists; the reward still takes a
        // new entry (no mint into an existing stack, DUR-03 §39.1).
        let entries = [entry(5, "fixture:b3.coin", 10, 4), entry(6, "x", 1, 2)];
        let position = plan(&coin, 30, false, &entries, 20).expect("admitted");
        assert_eq!(position.parent_item_instance_id, id(1));
        assert_eq!(position.placement_ordinal, 5);
        assert_eq!(
            plan(&coin, 1, false, &[], 20)
                .expect("admitted")
                .placement_ordinal,
            1
        );
    }

    #[test]
    fn every_refusal_is_typed() {
        use RewardClaimRefusal as R;
        let coin = facts("fixture:b3.coin", COIN);
        let stone = facts("fixture:b3.stone", ItemStackClass::NonStackable);
        let full: Vec<BackpackEntry> = (1..=20_u8)
            .map(|n| entry(100 + n, "x", 1, u64::from(n)))
            .collect();
        assert_eq!(plan(&coin, 1, true, &[], 20), Err(R::AlreadyClaimed));
        // A claimed chest is refused before any room check.
        assert_eq!(plan(&coin, 1, true, &full, 20), Err(R::AlreadyClaimed));
        // §17.2: a pending claim refuses a new command; a claimed one stays
        // AlreadyClaimed, and pending is checked before room.
        assert_eq!(
            plan_with(&coin, 1, false, true, &[], 20),
            Err(R::ClaimPending)
        );
        assert_eq!(
            plan_with(&coin, 1, true, true, &[], 20),
            Err(R::AlreadyClaimed)
        );
        assert_eq!(
            plan_with(&coin, 1, false, true, &full, 20),
            Err(R::ClaimPending)
        );
        let mut bag = facts("fixture:b3.bag", ItemStackClass::NonStackable);
        bag.container_capacity = Some(8);
        assert!(plan(&bag, 1, false, &[], 20).is_ok());
        assert_eq!(plan(&bag, 2, false, &[], 20), Err(R::RewardIsContainer));
        bag.container_capacity = Some(0);
        assert_eq!(plan(&bag, 1, false, &[], 20), Err(R::RewardIsContainer));
        assert_eq!(
            plan(&facts("u", ItemStackClass::Unknown), 1, false, &[], 20),
            Err(R::UnknownStackClass)
        );
        assert_eq!(
            plan(
                &facts(
                    "u",
                    ItemStackClass::Stackable {
                        proven_maximum: Some(101)
                    }
                ),
                1,
                false,
                &[],
                20
            ),
            Err(R::UnsupportedStackMaximum)
        );
        assert_eq!(
            plan(&stone, 2, false, &[], 20),
            Err(R::QuantityAboveStackMaximum)
        );
        assert_eq!(
            plan(&coin, 101, false, &[], 20),
            Err(R::QuantityAboveStackMaximum)
        );
        assert_eq!(
            plan(&coin, 0, false, &[], 20),
            Err(R::QuantityAboveStackMaximum)
        );
        assert_eq!(plan(&coin, 1, false, &full, 20), Err(R::MainBackpackFull));
        assert_eq!(
            plan(&coin, 1, false, &full[..3], 3),
            Err(R::MainBackpackFull)
        );
        assert_eq!(
            plan(&coin, 1, false, &[], 21),
            Err(R::UnsupportedContainerCapacity)
        );
        assert_eq!(
            plan(&coin, 1, false, &[], 0),
            Err(R::UnsupportedContainerCapacity)
        );
        let backpack = backpack_facts(20);
        let no_slot = plan_reward_claim_mint(&RewardPlanInput {
            item: &coin,
            quantity: 1,
            backpack: &backpack,
            already_claimed: false,
            claim_pending: false,
            slot: None,
            entries: &[],
        });
        assert_eq!(no_slot, Err(R::NoMainBackpack));
        let other_slot = InventoryItem {
            item_instance_id: id(1),
            definition: definition("fixture:other.backpack"),
            quantity: 1,
        };
        let mismatch = plan_reward_claim_mint(&RewardPlanInput {
            item: &coin,
            quantity: 1,
            backpack: &backpack,
            already_claimed: false,
            claim_pending: false,
            slot: Some(&other_slot),
            entries: &[],
        });
        assert_eq!(mismatch, Err(R::DefinitionMismatch));
        // The last free entry is admitted (strict count < capacity).
        assert!(plan(&coin, 100, false, &full[..19], 20).is_ok());
    }

    pub(super) fn request(
        achievement: Option<(&str, AchievementCatalogueLookup)>,
    ) -> RewardClaimMintRequest {
        use crate::foundation::{CommandId, GameSessionId};
        RewardClaimMintRequest {
            cooldown_hours: None,
            backpack_outputs: false,
            additional_items: Vec::new(),
            command: CommandRef::new(
                GameSessionId::decode(&id(50)).expect("session"),
                CommandId::new(7).expect("command"),
            ),
            claim: TypedDefinitionRef {
                family: "RewardClaim".into(),
                production_key: "fixture:chest.claim".into(),
                revision_ref: "definition-r1".into(),
            },
            source_placement: "fixture:placement.chest".into(),
            item: facts("fixture:b3.coin", COIN),
            quantity: 3,
            contents: Vec::new(),
            root_text: None,
            root_fluid_subtype: None,
            root_charges_remaining: None,
            backpack: backpack_facts(20),
            content_revision: "content-1".into(),
            ruleset_revision: "ruleset-1".into(),
            sim_revision: "sim-1".into(),
            achievement: achievement.map(|(key, catalogue)| RewardClaimAchievement {
                key: key.into(),
                catalogue,
            }),
            quest_transition: None,
            key_number: None,
        }
    }

    #[test]
    fn native_claim_cooldown_binds_the_frozen_policy() {
        let character = CharacterId::from_bytes(id(41)).expect("character");
        let once = request(None);
        let mut repeat = once.clone();
        repeat.cooldown_hours = std::num::NonZeroU16::new(168);
        assert_eq!(cooldown_ms(&repeat), Some(604_800_000));
        assert!(validate_request(&repeat).is_ok());
        assert_ne!(
            intent_binding(&once, character).expect("once binding"),
            intent_binding(&repeat, character).expect("cooldown binding")
        );
        let before = intent_binding(&repeat, character).expect("cooldown binding");
        repeat.cooldown_hours = std::num::NonZeroU16::new(169);
        assert_ne!(before, intent_binding(&repeat, character).expect("new cooldown binding"));
        repeat.quest_transition = Some("oteryn:quest-transition/test.chest".into());
        assert!(matches!(validate_request(&repeat), Err(RewardClaimMintError::InvalidInput)));
    }

    #[test]
    fn the_quest_transition_is_validated_and_bound_into_the_intent() {
        const TRANSITION: &str = "oteryn:quest-transition/test.chest";
        let with = |transition: Option<&str>, achievement| RewardClaimMintRequest {
            backpack_outputs: false,
            additional_items: Vec::new(),
            quest_transition: transition.map(Into::into),
            ..request(achievement)
        };
        assert!(validate_request(&with(Some(TRANSITION), None)).is_ok());
        for key in ["canary:quest/1", "oteryn:", "oteryn:bad key"] {
            assert!(matches!(
                validate_request(&with(Some(key), None)),
                Err(RewardClaimMintError::InvalidInput)
            ));
        }
        // `None` appends nothing: the binding pinned above is unchanged.
        let character = CharacterId::from_bytes(id(41)).expect("character");
        let bind =
            |request: &RewardClaimMintRequest| intent_binding(request, character).expect("binding");
        let retired = || {
            Some((
                "oteryn:achievement/allow_cookies",
                AchievementCatalogueLookup::Retired,
            ))
        };
        let bindings = [
            bind(&with(None, None)),
            bind(&with(Some(TRANSITION), None)),
            bind(&with(Some("oteryn:quest-transition/other"), None)),
            bind(&with(None, retired())),
            bind(&with(Some(TRANSITION), retired())),
        ];
        assert_eq!(bindings[0], bind(&request(None)));
        for (index, binding) in bindings.iter().enumerate() {
            assert!(bindings[index + 1..].iter().all(|other| other != binding));
        }
    }

    #[test]
    fn the_key_number_is_validated_and_bound_into_the_intent() {
        let key = |number: Option<u16>| RewardClaimMintRequest {
            backpack_outputs: false,
            additional_items: Vec::new(),
            item: facts("fixture:b3.key", ItemStackClass::NonStackable),
            quantity: 1,
            key_number: number,
            ..request(None)
        };
        assert!(validate_request(&key(Some(1))).is_ok());
        assert!(validate_request(&key(Some(u16::MAX))).is_ok());
        let refused = [
            key(Some(0)),
            RewardClaimMintRequest {
                backpack_outputs: false,
                additional_items: Vec::new(),
                quantity: 2,
                ..key(Some(10))
            },
            RewardClaimMintRequest {
                backpack_outputs: false,
                additional_items: Vec::new(),
                item: facts("fixture:b3.coin", COIN),
                ..key(Some(10))
            },
            RewardClaimMintRequest {
                backpack_outputs: false,
                additional_items: Vec::new(),
                item: backpack_facts(8),
                ..key(Some(10))
            },
        ];
        for request in &refused {
            assert!(matches!(
                validate_request(request),
                Err(RewardClaimMintError::InvalidInput)
            ));
        }
        // `None` appends nothing; each number has its own binding.
        let character = CharacterId::from_bytes(id(41)).expect("character");
        let bind =
            |request: &RewardClaimMintRequest| intent_binding(request, character).expect("binding");
        let with_quest = |number| RewardClaimMintRequest {
            backpack_outputs: false,
            additional_items: Vec::new(),
            quest_transition: Some("oteryn:quest-transition/test.chest".into()),
            ..key(number)
        };
        let bindings = [
            bind(&key(None)),
            bind(&key(Some(1))),
            bind(&key(Some(256))),
            bind(&key(Some(u16::MAX))),
            bind(&with_quest(None)),
            bind(&with_quest(Some(1))),
        ];
        for (index, binding) in bindings.iter().enumerate() {
            assert_eq!(binding[0], INTENT_BINDING_VERSION);
            assert!(bindings[index + 1..].iter().all(|other| other != binding));
        }
    }

    #[test]
    fn the_achievement_is_validated_and_bound_into_the_intent() {
        use AchievementCatalogueLookup as Lookup;
        const KEY: &str = "oteryn:achievement/allow_cookies";
        let earnable = |revision: &str| Lookup::Earnable {
            revision: revision.into(),
        };
        assert!(validate_request(&request(None)).is_ok());
        assert!(validate_request(&request(Some((KEY, earnable("r1"))))).is_ok());
        assert!(validate_request(&request(Some((KEY, Lookup::Retired)))).is_ok());
        assert!(matches!(
            validate_request(&request(Some((KEY, Lookup::Absent)))),
            Err(RewardClaimMintError::UnknownAchievement)
        ));
        for (key, catalogue) in [
            ("oteryn:achievement/Allow", earnable("r1")),
            ("oteryn:achievement/allow", earnable("-r1")),
            ("oteryn:achievement/", Lookup::Absent),
        ] {
            assert!(matches!(
                validate_request(&request(Some((key, catalogue)))),
                Err(RewardClaimMintError::InvalidInput)
            ));
        }

        // Each achievement intent has its own binding. `None` appends
        // nothing, so a claim without one keeps its pre-achievement binding
        // (pinned to the v2 placement binding without achievement support: an
        // in-flight reservation stays resumable).
        let character = CharacterId::from_bytes(id(41)).expect("character");
        let bind =
            |request: &RewardClaimMintRequest| intent_binding(request, character).expect("binding");
        let hex: String = bind(&request(None))
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        assert_eq!(
            hex,
            "0252d6f592be772f020fb5db54324d97e34502c6980dac6371fca8fc3105cac126"
        );
        let bindings = [
            bind(&request(None)),
            bind(&request(Some((KEY, earnable("r1"))))),
            bind(&request(Some((KEY, earnable("r2"))))),
            bind(&request(Some((KEY, Lookup::Retired)))),
            bind(&request(Some(("oteryn:achievement/other", earnable("r1"))))),
        ];
        for (index, binding) in bindings.iter().enumerate() {
            assert_eq!(binding[0], INTENT_BINDING_VERSION);
            assert!(bindings[index + 1..].iter().all(|other| other != binding));
        }
    }

    #[test]
    fn reward_fluid_is_bound_and_rejects_non_vessel_shapes() {
        let mut filled = request(None);
        filled.item = backpack_facts(8);
        filled.quantity = 1;
        filled.contents = vec![RewardClaimMintContent {
            charges_remaining: None,
            item: facts("fixture:waterskin", ItemStackClass::NonStackable),
            quantity: 1,
            key_number: None,
            text: None,
            fluid_subtype: Some(16),
        }];
        assert!(validate_request(&filled).is_ok());
        let character = CharacterId::from_bytes(id(41)).expect("character");
        let bound = intent_binding(&filled, character).expect("filled intent");
        for fluid in [None, Some(17)] {
            let mut changed = filled.clone();
            changed.contents[0].fluid_subtype = fluid;
            assert_ne!(intent_binding(&changed, character).expect("intent"), bound);
        }
        for shape in ["zero", "quantity", "stack", "container", "key", "text"] {
            let mut changed = filled.clone();
            let child = &mut changed.contents[0];
            match shape {
                "zero" => child.fluid_subtype = Some(0),
                "quantity" => child.quantity = 2,
                "stack" => child.item.stack = COIN,
                "container" => child.item.container_capacity = Some(8),
                "key" => child.key_number = Some(3801),
                _ => child.text = Some("source text".into()),
            }
            assert!(validate_request(&changed).is_err(), "{shape}");
        }
    }

    #[test]
    fn filled_fluid_rewards_bind_subtypes_and_refuse_ambiguous_shapes() {
        let character = CharacterId::from_bytes(id(41)).expect("character");
        let mut empty = request(None);
        empty.item = facts("fixture:vial", ItemStackClass::NonStackable);
        empty.quantity = 1;
        let mut filled = empty.clone();
        filled.root_fluid_subtype = Some(6);
        assert!(validate_request(&filled).is_ok());
        assert_ne!(
            intent_binding(&empty, character).expect("empty intent"),
            intent_binding(&filled, character).expect("filled intent")
        );
        let mut wine = filled.clone();
        wine.root_fluid_subtype = Some(2);
        assert_ne!(
            intent_binding(&filled, character).expect("filled intent"),
            intent_binding(&wine, character).expect("wine intent")
        );
        for mutation in ["empty subtype", "stack", "key", "text", "container"] {
            let mut changed = filled.clone();
            match mutation {
                "empty subtype" => changed.root_fluid_subtype = Some(0),
                "stack" => changed.item.stack = COIN,
                "key" => changed.key_number = Some(3801),
                "text" => changed.root_text = Some("authored".into()),
                _ => changed.item.container_capacity = Some(4),
            }
            assert!(validate_request(&changed).is_err(), "{mutation}");
        }
        let mut bag = request(None);
        bag.item = backpack_facts(4);
        bag.quantity = 1;
        bag.contents = vec![RewardClaimMintContent {
            item: filled.item.clone(),
            quantity: 1,
            key_number: None,
            text: None,
            fluid_subtype: Some(6),
            charges_remaining: None,
        }];
        assert!(validate_request(&bag).is_ok());
        let before = intent_binding(&bag, character).expect("bag intent");
        bag.contents[0].fluid_subtype = Some(15);
        assert_ne!(
            before,
            intent_binding(&bag, character).expect("changed bag intent")
        );
        bag.contents[0].fluid_subtype = Some(0);
        assert!(validate_request(&bag).is_err());
    }

    #[test]
    fn container_contents_are_complete_bounded_and_part_of_the_frozen_intent() {
        let mut container = request(None);
        container.item = backpack_facts(24);
        container.quantity = 1;
        container.contents = vec![
            RewardClaimMintContent {
                fluid_subtype: None,
                item: facts("fixture:coin", COIN),
                quantity: 100,
                key_number: None,
                text: None,
                charges_remaining: None,
            },
            RewardClaimMintContent {
                fluid_subtype: None,
                item: facts("fixture:key", ItemStackClass::NonStackable),
                quantity: 1,
                key_number: Some(3801),
                text: None,
                charges_remaining: None,
            },
        ];
        assert!(validate_request(&container).is_ok());
        assert!(plan(&container.item, 1, false, &[], 20).is_ok());
        let character = CharacterId::from_bytes(id(41)).expect("character");
        let original = intent_binding(&container, character).expect("bound contents");
        for mutation in ["count", "order", "key", "missing child", "definition"] {
            let mut changed = container.clone();
            match mutation {
                "count" => changed.contents[0].quantity = 99,
                "order" => changed.contents.reverse(),
                "key" => changed.contents[1].key_number = Some(3802),
                "missing child" => {
                    changed.contents.pop();
                }
                _ => changed.contents[0].item.definition.revision_ref = "definition-r2".into(),
            }
            assert_ne!(
                intent_binding(&changed, character).expect("changed intent"),
                original,
                "{mutation}"
            );
        }
        for mutation in [
            "not a container",
            "root quantity",
            "overfull",
            "native bound",
            "unknown stack",
            "oversize stack",
            "invalid key",
            "key stack",
        ] {
            let mut changed = container.clone();
            match mutation {
                "not a container" => changed.item.container_capacity = None,
                "root quantity" => changed.quantity = 2,
                "overfull" => changed.item.container_capacity = Some(1),
                "native bound" => changed.contents = vec![changed.contents[0].clone(); 21],
                "unknown stack" => changed.contents[0].item.stack = ItemStackClass::Unknown,
                "oversize stack" => changed.contents[0].quantity = 101,
                "invalid key" => changed.contents[1].key_number = Some(0),
                _ => changed.contents[0].key_number = Some(3801),
            }
            assert!(validate_request(&changed).is_err(), "{mutation}");
        }
    }

    #[test]
    fn authored_container_text_is_bounded_and_bound_to_the_frozen_intent() {
        let mut container = request(None);
        container.item = backpack_facts(20);
        container.quantity = 1;
        container.contents = vec![RewardClaimMintContent {
            fluid_subtype: None,
            item: facts("fixture:book", ItemStackClass::NonStackable),
            quantity: 1,
            key_number: None,
            text: Some("source-authored text".into()),
            charges_remaining: None,
        }];
        assert!(validate_request(&container).is_ok());
        let character = CharacterId::from_bytes(id(41)).expect("character");
        let original = intent_binding(&container, character).expect("text binding");
        for body in [None, Some("different text".to_owned())] {
            let mut changed = container.clone();
            changed.contents[0].text = body;
            assert_ne!(
                intent_binding(&changed, character).expect("changed binding"),
                original
            );
        }
        for body in [
            "".to_owned(),
            "\0".to_owned(),
            "x".repeat(4001),
            "x".repeat(7997),
            "é".repeat(3999),
        ] {
            let mut changed = container.clone();
            changed.contents[0].text = Some(body);
            assert!(validate_request(&changed).is_err());
        }
        let mut stack = container.clone();
        stack.contents[0].item.stack = COIN;
        assert!(validate_request(&stack).is_err());
        let mut large = container;
        large.contents[0].text = Some("é".repeat(3998));
        assert!(validate_request(&large).is_ok());
        large.contents = vec![large.contents[0].clone(); 4];
        assert!(matches!(
            validate_request(&large),
            Err(RewardClaimMintError::CapacityExceeded)
        ));
    }

    #[test]
    fn authored_leaf_text_is_bounded_and_bound_to_the_frozen_intent() {
        let mut book = request(None);
        book.item = facts("fixture:book", ItemStackClass::NonStackable);
        book.quantity = 1;
        book.root_text = Some("source-authored text".into());
        assert!(validate_request(&book).is_ok());
        let character = CharacterId::from_bytes(id(41)).expect("character");
        let original = intent_binding(&book, character).expect("text binding");
        for body in [None, Some("different text".to_owned())] {
            let mut changed = book.clone();
            changed.root_text = body;
            assert_ne!(
                intent_binding(&changed, character).expect("changed binding"),
                original
            );
        }
        for body in [
            "".to_owned(),
            "\0".to_owned(),
            "x".repeat(4001),
            "x".repeat(7997),
            "é".repeat(3999),
        ] {
            let mut changed = book.clone();
            changed.root_text = Some(body);
            assert!(validate_request(&changed).is_err());
        }
        for mutation in ["quantity", "stack", "container", "key"] {
            let mut changed = book.clone();
            match mutation {
                "quantity" => changed.quantity = 2,
                "stack" => changed.item.stack = COIN,
                "container" => changed.item.container_capacity = Some(8),
                _ => changed.key_number = Some(3002),
            }
            assert!(validate_request(&changed).is_err(), "{mutation}");
        }
        book.root_text = Some("é".repeat(3998));
        assert!(validate_request(&book).is_ok());
    }

    #[test]
    fn the_grant_source_event_is_the_claim_of_the_character() {
        let achievement = RewardClaimAchievement {
            key: "oteryn:achievement/allow_cookies".into(),
            catalogue: AchievementCatalogueLookup::Retired,
        };
        let character = CharacterId::from_bytes(id(41)).expect("character");
        let claim = request(None).claim;
        let grant = achievement_grant(&achievement, character, &claim).expect("grant");
        assert_eq!(grant.source.kind, ACHIEVEMENT_SOURCE_KIND);
        assert_eq!(grant.source.event_id.len(), 48);
        assert_eq!(&grant.source.event_id[..16], character.as_bytes());
        // The claim revision is not part of the claim's identity (D40).
        let mut revised = claim.clone();
        revised.revision_ref = "definition-r2".into();
        assert_eq!(
            achievement_grant(&achievement, character, &revised)
                .expect("grant")
                .source,
            grant.source
        );
        let mut other = claim.clone();
        other.production_key = "fixture:chest.other".into();
        assert_ne!(
            achievement_grant(&achievement, character, &other)
                .expect("grant")
                .source,
            grant.source
        );
        let second = CharacterId::from_bytes(id(44)).expect("character");
        assert_ne!(
            achievement_grant(&achievement, second, &claim)
                .expect("grant")
                .source,
            grant.source
        );
    }
    #[test]
    fn backpack_output_layout_is_bound_and_counts_the_root_entry() {
        let mut nested = request(None);
        let child = RewardClaimMintContent {
            item: nested.item.clone(),
            quantity: 3,
            key_number: None,
            text: None,
            fluid_subtype: None,
            charges_remaining: None,
        };
        nested.item = nested.backpack.clone();
        nested.quantity = 1;
        nested.contents = vec![child];
        assert!(contents::validate(&nested).is_ok());
        let mut flat = nested.clone();
        flat.backpack_outputs = true;
        assert!(contents::validate(&flat).is_ok());
        let character = CharacterId::from_bytes(id(41)).expect("character");
        assert_ne!(
            intent_binding(&nested, character).expect("nested binding"),
            intent_binding(&flat, character).expect("backpack binding")
        );
        flat.backpack.container_capacity = Some(1);
        assert!(
            contents::validate(&flat).is_err(),
            "the root also needs a free entry"
        );
        flat.contents.clear();
        assert!(
            contents::validate(&flat).is_err(),
            "a layout flag cannot describe an empty plan"
        );
    }
}

pub(super) mod marlin_trophy;
pub(super) mod npc_program;
