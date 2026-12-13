//! VSL-COMBAT-01 Combat D2b/D3-2: compose one committed creature death into
//! its two independent reward descendants (§24.1): the death's corpse MINT
//! followed by a bounded loot MINT batch into that corpse's container
//! (D3 §4.1) through `durability::item_mint`, and one XP award through
//! `durability::character_progression`. They are never one distributed
//! transaction (~:455): each runs to its own terminal `Result`, and a
//! failure in one never blocks, retries or rolls back the other.
//!
//! The composition point is right after Combat's own [`super::
//! project_fixed_one_creature_death`] projects the committed lethal
//! occurrence. In that same owner turn, under the runtime lock, the caller
//! captures one owned, `Copy` [`ProjectedCreatureDeathFacts`] value through
//! [`capture_projected_death_facts`] (ARCH-KILL-REWARD-LOGOUT-1 §1.2), then
//! releases every channel guard before any revision slot is acquired or any
//! durable call is awaited. The settle functions take only those facts, so
//! this module never re-derives death facts from caller bytes and never holds
//! the runtime borrow across durable I/O.
//!
//! CHARM-2 adds one more independent descendant after XP
//! ([`settle_creature_death_rewards_with_bestiary`]): the principal's
//! Bestiary kill through `durability::bestiary_progress`, under the same
//! gameplay fence and the same memoized (death, character) occurrence.
//!
//! Both revision-advancing descendants run in the principal's revision slot
//! (CHAR-REV-SEQ-1), which the caller acquires before it takes the runtime
//! lock and holds for the whole chain: XP commits at the slot's cursor, and
//! Bestiary takes the revision XP committed, so no other Character write can
//! commit between them.

use crate::domain::CharacterRevision;
use crate::domain::bestiary::{BestiaryError, BestiaryKillCredit, BestiaryRace};
use crate::domain::progression::{FiniteProgressionPolicy, ProgressionRevisionContext};
use crate::durability::DurabilityRoot;
use crate::durability::bestiary_progress::{
    BestiaryKillOccurrence, BestiaryKillOutcome, BestiaryKillRequest, BestiaryProgressError,
};
use crate::durability::character_authority::{
    CharacterAuthorityError, ReconciledCharacterAuthority,
};
use crate::durability::character_progression::{
    CharacterProgressionError, CurrentCharacterGameplayFence, ExperienceAwardRequest,
    ExperienceCommitOutcome, ExperienceRewardOccurrence, ProgressionInitializationOutcome,
    ProgressionInitializationRequest,
};
use crate::durability::character_revision_sequencer::RevisionSlot;
use crate::durability::item_mint::{
    CORPSE_MATERIALIZATION_PURPOSE_KEY, CommittedItemMint, CorpseContainerPlacement,
    CorpseLootMintRequest, GroundPlacement, ItemMintCause, ItemMintError, ItemMintOutcome,
    ItemMintRequest, TypedDefinitionRef,
};
use crate::durability::runtime_scope_assignment::NodeIncarnationProof;
use crate::durability::spell_owner_commit::SpellLanePermit;
use oteryn_gameplay_items::loot_plan::{
    LootDefinitionRef, LootPlan, LootPlanDeathKey, LootPlanError, LootTableDefinition,
    plan_creature_loot,
};
use oteryn_simulation_determinism::ExactI64;
use {
    crate::foundation::{
        CharacterId, CreatureDeathOccurrenceKey, CurrentOwnerCombatDeath, ExactActorRef,
        GameSessionId, MovementLocalPosition,
    },
    oteryn_gameplay_domain::domain::carrier_values::CarrierError,
};

/// `COMBAT01-INFLIGHT-LOOT-MINTS-PER-SCOPE` (D78, resource rows decision
/// §4.1, row 7): at most 64 in-flight loot MINTs per scope at once. Checked
/// before any entry of a death's plan is minted, against the caller-tracked
/// count of MINTs already in flight elsewhere in the same scope.
pub const COMBAT01_INFLIGHT_LOOT_MINTS_PER_SCOPE_MAX: usize = 64;
pub use crate::foundation::loot_data::GAMEITEM01_CORPSE_CONTAINER_ENTRIES_MAX;
/// `COMBAT01-XP-DESCENDANTS-PER-DEATH` (§4.1, row 9): exactly one. Enforced
/// structurally: [`settle_creature_death_rewards`] issues at most one
/// `commit_character_experience` call per invocation, keyed by an occurrence
/// the physical Channel owner memoizes once per (death, character)
/// ([`CurrentOwnerCombatDeath::reward_occurrence`], captured into
/// [`ProjectedCreatureDeathFacts`]), so a repeated composition call reuses it
/// rather than creating a second descendant.
pub const COMBAT01_XP_DESCENDANTS_PER_DEATH_MAX: usize = 1;
/// `COMBAT01-REWARD-PRINCIPALS` (§4.1, row 10): exactly one reward principal
/// per death in this single-principal slice.
pub const COMBAT01_REWARD_PRINCIPALS_MAX: usize = 1;

/// `COMBAT01-DEATH-WORKFLOWS-PER-SCOPE` (row 3) is intentionally not
/// registered by this module: its own decision text records the failure
/// mode as "structurally unreachable" (bounded by the creature-count
/// envelope, a different, still-unregistered row), and this composition has
/// no scope-wide active-workflow counter to check. Registering an
/// unenforced ceiling here would be a fake guard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(
    clippy::enum_variant_names,
    reason = "each variant names its registered ceiling that was exceeded"
)]
pub enum CombatResourceLimitError {
    InflightLootMintsPerScopeExceeded,
    RewardPrincipalsExceeded,
    CorpseContainerEntriesExceeded,
}

impl std::fmt::Display for CombatResourceLimitError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InflightLootMintsPerScopeExceeded => {
                formatter.write_str("COMBAT01-INFLIGHT-LOOT-MINTS-PER-SCOPE exceeded")
            }
            Self::RewardPrincipalsExceeded => {
                formatter.write_str("COMBAT01-REWARD-PRINCIPALS exceeded")
            }
            Self::CorpseContainerEntriesExceeded => {
                formatter.write_str("GAMEITEM01-CORPSE-CONTAINER-ENTRIES-MAX exceeded")
            }
        }
    }
}

impl std::error::Error for CombatResourceLimitError {}

/// `COMBAT01-REWARD-PRINCIPALS`: reject up front, before planning or
/// minting anything, unless exactly one reward principal was supplied.
pub fn check_reward_principal_count(count: usize) -> Result<(), CombatResourceLimitError> {
    if count == 0 || count > COMBAT01_REWARD_PRINCIPALS_MAX {
        return Err(CombatResourceLimitError::RewardPrincipalsExceeded);
    }
    Ok(())
}

/// `COMBAT01-INFLIGHT-LOOT-MINTS-PER-SCOPE`: reject the whole plan, before
/// any entry is frozen, if adding it to the scope's already in-flight MINT
/// count would exceed the ceiling.
pub fn check_inflight_loot_mint_capacity(
    inflight_before_this_death: usize,
    plan_entries: usize,
) -> Result<(), CombatResourceLimitError> {
    let total = inflight_before_this_death
        .checked_add(plan_entries)
        .ok_or(CombatResourceLimitError::InflightLootMintsPerScopeExceeded)?;
    if total > COMBAT01_INFLIGHT_LOOT_MINTS_PER_SCOPE_MAX {
        return Err(CombatResourceLimitError::InflightLootMintsPerScopeExceeded);
    }
    Ok(())
}

/// `GAMEITEM01-CORPSE-CONTAINER-ENTRIES-MAX`: reject the whole plan, before
/// the corpse or any entry is frozen, if its accepted entry count exceeds the
/// corpse container's capacity. This prevents only a capacity-caused partial
/// commit, never a generation-ending one (D52).
pub fn check_corpse_container_capacity(
    plan_entries: usize,
) -> Result<(), CombatResourceLimitError> {
    if plan_entries > GAMEITEM01_CORPSE_CONTAINER_ENTRIES_MAX {
        return Err(CombatResourceLimitError::CorpseContainerEntriesExceeded);
    }
    Ok(())
}

/// Ground-placement facts a caller resolves once per death (map/content/
/// ruleset/sim revisions and the room placement context); this module never
/// invents them.
#[derive(Debug, Clone)]
pub struct DeathGroundContext {
    /// Spawn key, claimed cycle and qualified policy captured from this exact boss actor.
    pub boss_spawn: Option<(String, u64, oteryn_gameplay_content::content::BossPolicy)>,
    pub map_revision: String,
    pub content_revision: String,
    pub ruleset_revision: String,
    pub sim_revision: String,
    pub native_room_placement_context: Vec<u8>,
}

/// The single reward principal of one death (`COMBAT01-REWARD-PRINCIPALS`):
/// who is awarded XP, and the current gameplay fence R7 P03 requires to
/// award it.
#[derive(Debug, Clone, Copy)]
pub struct RewardPrincipal {
    /// The rewarded character is the fence's own `character_id`: there is no
    /// second identity field that could disagree with the XP writer's fence.
    pub gameplay_fence: CurrentCharacterGameplayFence,
}

/// The one progression policy binding shared by the D88 initializer and the
/// R7 P03 XP writer (`docs/agents/tasks/archive/OTV2-20260928-char-
/// progression-init.md`: "the same policy binding it passes to the XP
/// writer").
#[derive(Debug, Clone)]
pub struct RewardProgressionBinding<const N: usize> {
    pub context: ProgressionRevisionContext<String>,
    pub policy_revision: String,
    pub reward_revision: String,
    pub policy: FiniteProgressionPolicy<String, N>,
}

impl<const N: usize> RewardProgressionBinding<N> {
    /// ARCH-PROGRESSION-SOURCE-0 §1.4: the binding of one admission, from the policy its
    /// pinned `CharacterProgressionContent` forms with the Character root's three revisions
    /// (`policy_for`). The binding's revisions are the policy's own, so they cannot disagree.
    pub fn from_content(policy: FiniteProgressionPolicy<String, N>) -> Self {
        Self {
            context: policy.context.clone(),
            policy_revision: policy.policy_revision.clone(),
            reward_revision: policy.reward_revision.clone(),
            policy,
        }
    }

    fn initialization_request(&self) -> ProgressionInitializationRequest<N> {
        ProgressionInitializationRequest {
            context: self.context.clone(),
            policy_revision: self.policy_revision.clone(),
            reward_revision: self.reward_revision.clone(),
            policy: self.policy.clone(),
        }
    }

    fn award_request(
        &self,
        occurrence: ExperienceRewardOccurrence,
        amount: ExactI64,
    ) -> ExperienceAwardRequest<N> {
        ExperienceAwardRequest {
            occurrence,
            amount,
            context: self.context.clone(),
            policy_revision: self.policy_revision.clone(),
            reward_revision: self.reward_revision.clone(),
            policy: self.policy.clone(),
        }
    }
}

/// Complete semantic input of one death's reward composition.
#[derive(Debug, Clone)]
pub struct CreatureDeathRewardInput<const N: usize> {
    /// Roster ready once this death's final physical rewards materialize.
    pub boss_achievement: Option<crate::durability::account_achievement::BossDeathAchievementWork>,
    /// Trusted one-shot Newhaven gear; consumed in the atomic corpse/loot transaction.
    pub tutorial_corruptor: Option<crate::durability::tutorial_corruptor::TutorialCorruptorClaim>,
    /// The retained Bakragore callback selected a child that must commit with the corpse.
    pub atomic_source_loot: bool,
    /// The corpse `ItemInstance`'s definition, supplied by the caller exactly
    /// as the loot definitions are (Content binding of `i00005801` waits on
    /// the Content revision, D3-7).
    pub corpse_item: Option<LootDefinitionRef>,
    pub loot_table_ref: Option<LootDefinitionRef>,
    pub loot_table: LootTableDefinition,
    pub ground: DeathGroundContext,
    pub inflight_loot_mints_before_this_death: usize,
    pub reward_principals: Vec<RewardPrincipal>,
    pub xp_amount: ExactI64,
    /// §1.5: the seam's progression binding. `None` while no Character
    /// progression owner is composed: the death then settles its corpse and
    /// loot only, and both the XP and the Bestiary descendants return
    /// `NoProgressionBinding` without a write. Such a death is final; it is
    /// never retried for XP when a binding appears.
    pub progression: Option<RewardProgressionBinding<N>>,
}

/// §1.3: the reward principal's complete identity, read in the owner turn
/// that projects the death. A successor session or lease of the same
/// Character never matches it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CapturedRewardPrincipal {
    pub character: CharacterId,
    pub lease_generation: u64,
    pub session: GameSessionId,
    pub actor: ExactActorRef,
}

impl CapturedRewardPrincipal {
    /// `true` only for a gameplay fence of this exact Character, lease
    /// generation and session.
    fn admits(&self, fence: &CurrentCharacterGameplayFence) -> bool {
        fence.character_id.as_bytes() == self.character.as_bytes()
            && fence.character_lease_generation == self.lease_generation
            && fence.game_session_id == self.session
    }
}

/// §1.2: the owned facts of one projected creature death, captured by
/// [`capture_projected_death_facts`] in the owner turn that projects it,
/// while the runtime lock is held. Every settle reads only these, after the
/// channel guards are released.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProjectedCreatureDeathFacts {
    /// Live World robbery firing proven by the exact Channel spawn receipt.
    pub bank_robbery: Option<[u8; 16]>,
    /// Captured daily selection on the lethal turn; retries preserve this multiplier.
    pub boosted_boss: bool,
    /// Server wall clock captured by the lethal producer for durable slot history.
    pub died_at_unix_ms: u64,
    pub death: CreatureDeathOccurrenceKey,
    pub corpse: MovementLocalPosition,
    /// The death's single reward principal (§1.3); the settle refuses a
    /// gameplay fence of any other Character, lease generation or session.
    pub principal: CapturedRewardPrincipal,
    /// D132/§4.3: the owner's tie-broken top-damage winner, carried by the
    /// corpse MINT. The principal when no contributor was tracked.
    pub top_damage_character: CharacterId,
    /// The owner clock of the principal's last recorded damage; `None` when
    /// no clocked hit of the principal was recorded, which fails closed to no
    /// Bestiary credit.
    pub principal_last_damage_at_ms: Option<u64>,
    /// The owner clock of the turn that committed the lethal receipt, read
    /// from the retained projection, so a replayed projection keeps it.
    pub death_at_ms: u64,
    /// The memoized (death, principal) XP and Bestiary occurrence bytes.
    pub occurrence: [u8; 16],
}

/// §1.2: captures [`ProjectedCreatureDeathFacts`] for `actor`'s projected
/// death and the reward `principal` from the owner's own reads, the same
/// reads the settle made before this split. `turn_now_ms` is the projecting
/// turn's owner clock, used only when the retained projection carries none.
pub fn capture_projected_death_facts(
    owner: &mut CurrentOwnerCombatDeath<'_>,
    actor: ExactActorRef,
    principal: CapturedRewardPrincipal,
    principal_last_damage_at_ms: Option<u64>,
    turn_now_ms: u64,
) -> Result<ProjectedCreatureDeathFacts, CarrierError> {
    let (death, corpse) = owner.projected_death(actor)?;
    let death_at_ms = owner.projected_death_at_ms(actor)?.unwrap_or(turn_now_ms);
    let top_damage_character = owner
        .top_damage_character(actor)?
        .unwrap_or(principal.character);
    let (occurrence, _) = owner.reward_occurrence(actor, *principal.character.as_bytes())?;
    Ok(ProjectedCreatureDeathFacts {
        bank_robbery: None,
        boosted_boss: false,
        died_at_unix_ms: 0,
        death,
        corpse,
        principal,
        top_damage_character,
        principal_last_damage_at_ms,
        death_at_ms,
        occurrence,
    })
}

/// Refusals before either descendant runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CreatureDeathRewardAdmissionError {
    Limit(CombatResourceLimitError),
    /// The supplied gameplay fence is not the captured reward principal's:
    /// another Character, or a successor lease or session of the same one.
    PrincipalMismatch,
}

#[derive(Debug)]
pub enum CombatDeathRewardLootError {
    Plan(LootPlanError),
    Capacity(CombatResourceLimitError),
    /// The corpse's own MINT was refused (including the per-scope corpse cap,
    /// `CapacityExceeded`): no corpse and no loot exist for this death.
    Corpse(ItemMintError),
    /// A loot entry's MINT into the committed corpse was refused; already
    /// committed entries stay committed and the remainder is dropped (D52).
    /// It carries the committed corpse, which still binds to its projection.
    Mint(ItemMintError, CommittedItemMint),
}

/// One death's committed corpse and the loot entries minted into it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommittedCorpseLoot {
    pub corpse: CommittedItemMint,
    /// In flattened plan order, including entries inside dropped containers.
    pub entries: Vec<CommittedItemMint>,
}

#[derive(Debug)]
pub enum CombatDeathRewardXpError {
    /// §1.5: no progression binding is composed; nothing was written. The
    /// caller logs `kill_reward_refused reason=no_progression_binding` once
    /// for the death.
    NoProgressionBinding,
    /// D118: a zero share or exhausted stamina writes only the kill audit.
    NoExperienceAward,
    InvalidOccurrence,
    Progression(CharacterProgressionError),
}

/// Both descendants' terminal results. Each is independent: a `loot` error
/// carries no information about `xp` and vice versa, and both fields are
/// always populated (never short-circuited by the other).
#[derive(Debug)]
pub struct CreatureDeathRewardOutcome {
    /// Advisory committed child details, including entries preceding a later MINT error.
    pub committed_loot: Vec<(CommittedItemMint, LootDefinitionRef, u32)>,
    pub death: CreatureDeathOccurrenceKey,
    /// Ok(None) is an explicitly corpse-free source death, independent of XP.
    pub loot: Result<Option<CommittedCorpseLoot>, CombatDeathRewardLootError>,
    pub xp: Result<ExperienceCommitOutcome, CombatDeathRewardXpError>,
}

fn to_typed_definition(definition: &LootDefinitionRef) -> TypedDefinitionRef {
    TypedDefinitionRef {
        family: definition.family.clone(),
        production_key: definition.production_key.clone(),
        revision_ref: definition.revision_ref.clone(),
    }
}

/// The death-key seed `plan_creature_loot` plans from: the same
/// `CREATURE-DEATH-OCCURRENCE-IDENTITY-V1` fields as the real death key,
/// copied out (D2a's documented, deferred production wiring).
pub fn loot_plan_seed(death: CreatureDeathOccurrenceKey) -> LootPlanDeathKey {
    match death.runtime_scope() {
        crate::foundation::RuntimeScopeRefV1::Channel {
            world_id,
            channel_id,
        } => LootPlanDeathKey::new(
            *world_id.as_bytes(),
            *channel_id.as_bytes(),
            death.scope_ownership_generation().get(),
            death.actor_local_id(),
            death.actor_local_generation(),
        ),
        crate::foundation::RuntimeScopeRefV1::Instance {
            world_id,
            instance_id,
        } => LootPlanDeathKey::new_instance(
            *world_id.as_bytes(),
            instance_id,
            death.scope_ownership_generation().get(),
            death.actor_local_id(),
            death.actor_local_generation(),
        ),
    }
}

/// Place the corpse at the native death's captured position. The reference
/// encodes the exact death scope and actor generation, preserving Channel
/// bytes and tagging Instance custody separately for deterministic replay.
fn ground_placement(
    death: CreatureDeathOccurrenceKey,
    corpse: MovementLocalPosition,
    ground: &DeathGroundContext,
) -> GroundPlacement {
    let mut spatial_position = Vec::with_capacity(10);
    spatial_position.extend_from_slice(&corpse.x.to_be_bytes());
    spatial_position.extend_from_slice(&corpse.y.to_be_bytes());
    spatial_position.extend_from_slice(&corpse.floor.to_be_bytes());
    GroundPlacement {
        spatial_position,
        corpse_ref: death.native_bytes(),
        map_revision: ground.map_revision.clone(),
        content_revision: ground.content_revision.clone(),
        native_room_placement_context: ground.native_room_placement_context.clone(),
    }
}

/// Runs the loot descendant (D3 §4.1): plans and preflights the whole plan,
/// mints the corpse first (an ordinary Ground MINT at the corpse's position,
/// carrying the owner's top-damage winner), then mints each loot entry, in
/// table order, into `Container(parent = that corpse)` ordinal `i + 1`,
/// stopping at the first MINT failure (a fence failure mid batch would reject
/// every remaining entry too; nothing is gained by continuing past it).
/// Already-committed entries stay committed: this never retries or undoes a
/// prior `freeze`/`commit`, so a generation that ends mid-plan leaves the
/// corpse holding only the entries that did commit (D52).
#[allow(clippy::too_many_arguments)]
async fn settle_loot(
    permit: &SpellLanePermit,
    session: &DurabilitySession<'_, '_, '_>,
    death: CreatureDeathOccurrenceKey,
    corpse: MovementLocalPosition,
    top_damage_character_id: [u8; 16],
    ground: &DeathGroundContext,
    corpse_item: Option<&LootDefinitionRef>,
    loot_table_ref: Option<&LootDefinitionRef>,
    loot_table: &LootTableDefinition,
    inflight_before_this_death: usize,
    committed_loot: &mut Vec<(CommittedItemMint, LootDefinitionRef, u32)>,
    corpse_source: Option<TypedDefinitionRef>,
    bank_robbery: Option<[u8; 16]>,
    tutorial_corruptor: Option<crate::durability::tutorial_corruptor::TutorialCorruptorClaim>,
    atomic_source_loot: bool,
    boss_achievement: Option<crate::durability::account_achievement::BossDeathAchievementWork>,
) -> Result<Option<CommittedCorpseLoot>, CombatDeathRewardLootError> {
    let (corpse_item, loot_table_ref) = match (corpse_item, loot_table_ref) {
        (None, None) if loot_table.entries.is_empty() && tutorial_corruptor.is_none() => {
            return Ok(None);
        }
        (Some(corpse), Some(table)) => (corpse, table),
        _ => {
            return Err(CombatDeathRewardLootError::Corpse(
                ItemMintError::InvalidInput,
            ));
        }
    };
    let mut plan: LootPlan = plan_creature_loot(loot_plan_seed(death), loot_table_ref, loot_table)
        .map_err(CombatDeathRewardLootError::Plan)?;
    if let Some(claim) = &tutorial_corruptor {
        if claim.source_outputs().len() != claim.items().len() {
            return Err(CombatDeathRewardLootError::Corpse(
                ItemMintError::InvalidInput,
            ));
        }
        let mut ordinary_ordinal = u32::try_from(claim.items().len())
            .map_err(|_| CombatDeathRewardLootError::Corpse(ItemMintError::InvalidInput))?;
        // Extra event rolls already follow the appended guarantees. Compact
        // ordinary root slots instead of adding N to those existing positions.
        for entry in &mut plan.entries {
            if entry.parent.is_none()
                && !claim
                    .source_outputs()
                    .any(|(_, source)| source == entry.draw_ordinal)
            {
                ordinary_ordinal =
                    ordinary_ordinal
                        .checked_add(1)
                        .ok_or(CombatDeathRewardLootError::Corpse(
                            ItemMintError::InvalidInput,
                        ))?;
                entry.placement_ordinal = ordinary_ordinal;
            }
        }
        for (offset, (id, source)) in claim.source_outputs().enumerate() {
            let entry = plan
                .entries
                .iter_mut()
                .find(|entry| entry.parent.is_none() && entry.draw_ordinal == source)
                .ok_or(CombatDeathRewardLootError::Corpse(
                    ItemMintError::InvalidInput,
                ))?;
            if entry.item.production_key != format!("oteryn:item.tibia.i{id}")
                || entry.quantity != 1
            {
                return Err(CombatDeathRewardLootError::Corpse(
                    ItemMintError::InvalidInput,
                ));
            }
            // A replay's guaranteed causes do not change when ordinary loot
            // gains/loses a stamina, event or duplex roll before preparation.
            let purpose = crate::durability::tutorial_corruptor::guarantee_purpose(id);
            if purpose.len() > entry.purpose_key.len() {
                return Err(CombatDeathRewardLootError::Plan(
                    crate::combat::LootPlanError::PlanBytesExceeded,
                ));
            }
            entry.purpose_key = purpose;
            entry.draw_ordinal = u32::try_from(offset)
                .map_err(|_| CombatDeathRewardLootError::Corpse(ItemMintError::InvalidInput))?;
            entry.placement_ordinal = entry.draw_ordinal + 1;
        }
    }
    // W22a: a fluid subtype mints with its fluid state; only one beyond the fluid range is refused.
    if plan
        .entries
        .iter()
        .any(crate::combat::LootPlanEntry::needs_subtype_state)
    {
        return Err(CombatDeathRewardLootError::Plan(
            crate::combat::LootPlanError::UnsupportedItemSubtype,
        ));
    }
    check_inflight_loot_mint_capacity(inflight_before_this_death, plan.entries.len())
        .map_err(CombatDeathRewardLootError::Capacity)?;
    check_corpse_container_capacity(
        plan.entries
            .iter()
            .filter(|entry| entry.parent.is_none())
            .count(),
    )
    .map_err(CombatDeathRewardLootError::Capacity)?;

    // The corpse's cause reuses the loot-cause tuple with the reserved
    // sentinel purpose key, draw ordinal 0 and the corpse's own definition in
    // place of a loot table (D3 §4.1).
    let corpse_definition = to_typed_definition(corpse_item);
    let mut corpse_cause = ItemMintCause::from_creature_death(
        death,
        corpse_definition.clone(),
        CORPSE_MATERIALIZATION_PURPOSE_KEY.to_owned(),
        0,
    )
    .map_err(CombatDeathRewardLootError::Corpse)?;
    if let Some(source) = corpse_source {
        corpse_cause = corpse_cause
            .with_corpse_source(source)
            .map_err(CombatDeathRewardLootError::Corpse)?;
    }
    let corpse_request = ItemMintRequest {
        cause: corpse_cause,
        item: corpse_definition,
        quantity: 1,
        ground: ground_placement(death, corpse, ground),
        content_revision: ground.content_revision.clone(),
        ruleset_revision: ground.ruleset_revision.clone(),
        sim_revision: ground.sim_revision.clone(),
    };
    let mut corpse_candidate = session
        .root
        .freeze_item_mint(session.authority, session.node, corpse_request)
        .await
        .map_err(CombatDeathRewardLootError::Corpse)?;
    if bank_robbery.is_some()
        || boss_achievement.is_some()
        || atomic_source_loot
        || tutorial_corruptor.is_some()
        || plan.entries.iter().any(|entry| entry.parent.is_some())
    {
        let mut children = Vec::with_capacity(plan.entries.len());
        for entry in &plan.entries {
            let parent = match entry.parent {
                Some(index) => children.get(index).map(
                    |candidate: &crate::durability::item_mint::ItemMintCandidate| {
                        *candidate.item_instance_id()
                    },
                ),
                None => Some(*corpse_candidate.item_instance_id()),
            }
            .ok_or(CombatDeathRewardLootError::Corpse(
                ItemMintError::InvalidInput,
            ))?;
            let request = CorpseLootMintRequest {
                cause: ItemMintCause::from_creature_death(
                    death,
                    to_typed_definition(&plan.loot_table),
                    entry.purpose_key.clone(),
                    entry.draw_ordinal,
                )
                .map_err(CombatDeathRewardLootError::Corpse)?,
                item: to_typed_definition(&entry.item),
                quantity: entry.quantity,
                placement: CorpseContainerPlacement {
                    corpse_item_instance_id: parent,
                    placement_ordinal: entry.placement_ordinal,
                    fluid_subtype: entry.fluid_subtype(),
                },
                content_revision: ground.content_revision.clone(),
                ruleset_revision: ground.ruleset_revision.clone(),
                sim_revision: ground.sim_revision.clone(),
            };
            children.push(
                session
                    .root
                    .freeze_kill_loot_entry(session.authority, session.node, request)
                    .await
                    .map_err(CombatDeathRewardLootError::Corpse)?,
            );
        }
        let outcomes = session
            .root
            .commit_kill_loot_mints(
                permit,
                session.authority,
                session.node,
                &mut corpse_candidate,
                &mut children,
                top_damage_character_id,
                ground.boss_spawn.clone(),
                tutorial_corruptor,
                bank_robbery,
                boss_achievement.map(|work| (death, work)),
            )
            .await
            .map_err(CombatDeathRewardLootError::Corpse)?;
        let mut outcomes = outcomes.into_iter().map(committed);
        let corpse = outcomes.next().ok_or(CombatDeathRewardLootError::Corpse(
            ItemMintError::InvalidInput,
        ))?;
        let entries: Vec<_> = outcomes.collect();
        committed_loot.extend(
            entries
                .iter()
                .zip(&plan.entries)
                .map(|(mint, entry)| (mint.clone(), entry.item.clone(), entry.quantity)),
        );
        return Ok(Some(CommittedCorpseLoot { corpse, entries }));
    }
    let corpse_outcome = if let Some(boss) = &ground.boss_spawn {
        session
            .root
            .commit_boss_corpse_mint(
                permit,
                session.authority,
                session.node,
                &mut corpse_candidate,
                top_damage_character_id,
                boss.clone(),
            )
            .await
    } else if let Some(receipt) = corpse_candidate
        .confirmed_receipt(Some(top_damage_character_id))
        .map_err(CombatDeathRewardLootError::Corpse)?
    {
        Ok(ItemMintOutcome::AlreadyCommitted(receipt.clone()))
    } else {
        session
            .root
            .commit_corpse_mint(
                permit,
                session.authority,
                session.node,
                &mut corpse_candidate,
                top_damage_character_id,
            )
            .await
    }
    .map_err(CombatDeathRewardLootError::Corpse)?;
    let corpse_mint = committed(corpse_outcome);

    let mut entries = Vec::with_capacity(plan.entries.len());
    for (index, entry) in plan.entries.iter().enumerate() {
        let request = CorpseLootMintRequest {
            cause: ItemMintCause::from_creature_death(
                death,
                to_typed_definition(&plan.loot_table),
                entry.purpose_key.clone(),
                entry.draw_ordinal,
            )
            .map_err(|error| CombatDeathRewardLootError::Mint(error, corpse_mint.clone()))?,
            item: to_typed_definition(&entry.item),
            quantity: entry.quantity,
            placement: CorpseContainerPlacement {
                corpse_item_instance_id: corpse_mint.item_instance_id,
                // The preflight bounds `index` by the container capacity.
                placement_ordinal: u32::try_from(index + 1).map_err(|_| {
                    CombatDeathRewardLootError::Mint(
                        ItemMintError::InvalidInput,
                        corpse_mint.clone(),
                    )
                })?,
                fluid_subtype: entry.fluid_subtype(),
            },
            content_revision: ground.content_revision.clone(),
            ruleset_revision: ground.ruleset_revision.clone(),
            sim_revision: ground.sim_revision.clone(),
        };
        let mut candidate = session
            .root
            .freeze_corpse_loot_mint(session.authority, session.node, request)
            .await
            .map_err(|error| CombatDeathRewardLootError::Mint(error, corpse_mint.clone()))?;
        let outcome = match candidate
            .confirmed_receipt(None)
            .map_err(|error| CombatDeathRewardLootError::Mint(error, corpse_mint.clone()))?
        {
            Some(receipt) => Ok(ItemMintOutcome::AlreadyCommitted(receipt.clone())),
            None => {
                session
                    .root
                    .commit_corpse_loot_mint(
                        permit,
                        session.authority,
                        session.node,
                        &mut candidate,
                    )
                    .await
            }
        }
        .map_err(|error| CombatDeathRewardLootError::Mint(error, corpse_mint.clone()))?;
        let mint = committed(outcome);
        committed_loot.push((mint.clone(), entry.item.clone(), entry.quantity));
        entries.push(mint);
    }
    Ok(Some(CommittedCorpseLoot {
        corpse: corpse_mint,
        entries,
    }))
}

fn committed(outcome: ItemMintOutcome) -> CommittedItemMint {
    match outcome {
        ItemMintOutcome::Committed(result) | ItemMintOutcome::AlreadyCommitted(result) => result,
    }
}

/// Runs the single XP descendant: the memoized (death, character)
/// occurrence, the R7 P03 award, and the D88 initializer only when the
/// progression row is missing.
async fn settle_experience<const N: usize>(
    session: &DurabilitySession<'_, '_, '_>,
    slot: &mut RevisionSlot,
    occurrence_bytes: [u8; 16],
    principal: &RewardPrincipal,
    progression: &RewardProgressionBinding<N>,
    amount: ExactI64,
) -> Result<ExperienceCommitOutcome, CombatDeathRewardXpError> {
    // The occurrence is memoized per (death, character), so a retry replays
    // the same award: a retained receipt is replayed at its original revision
    // (the award's binding includes it), a new award commits at the slot's
    // cursor. Only a missing progression row runs the D88 initializer, and
    // the award is then attempted once more. A failed earlier initialization
    // therefore never strands the award (a retry re-initializes), and an
    // already advanced revision never rejects a legitimate replay.
    let occurrence = ExperienceRewardOccurrence::from_bytes(occurrence_bytes)
        .map_err(|_| CombatDeathRewardXpError::InvalidOccurrence)?;

    let original = session
        .root
        .reconcile_character_experience(session.authority, occurrence)
        .await
        .map_err(CombatDeathRewardXpError::Progression)?
        .map(|award| award.original_character_revision);

    match commit_experience(
        session,
        slot,
        principal,
        progression,
        occurrence,
        amount,
        original,
    )
    .await
    {
        Err(CharacterProgressionError::MissingProgressionState) => {}
        result => return result.map_err(CombatDeathRewardXpError::Progression),
    }
    // The initializer writes no revision; it is fenced at the slot's cursor.
    let expected_character_revision =
        slot.cursor(session.root, session.authority)
            .await
            .map_err(|error| {
                CombatDeathRewardXpError::Progression(match error {
                    CharacterAuthorityError::Unavailable(error) => {
                        CharacterProgressionError::Unavailable(error)
                    }
                    _ => CharacterProgressionError::AuthorityRejected,
                })
            })?;
    match session
        .root
        .initialize_character_progression(
            session.authority,
            session.node,
            CurrentCharacterGameplayFence {
                expected_character_revision,
                ..principal.gameplay_fence
            },
            progression.initialization_request(),
        )
        .await
    {
        Ok(ProgressionInitializationOutcome::Initialized(_))
        | Ok(ProgressionInitializationOutcome::AlreadyInitialized(_)) => {}
        Err(error) => return Err(CombatDeathRewardXpError::Progression(error)),
    }
    commit_experience(
        session,
        slot,
        principal,
        progression,
        occurrence,
        amount,
        None,
    )
    .await
    .map_err(CombatDeathRewardXpError::Progression)
}

async fn commit_experience<const N: usize>(
    session: &DurabilitySession<'_, '_, '_>,
    slot: &mut RevisionSlot,
    principal: &RewardPrincipal,
    progression: &RewardProgressionBinding<N>,
    occurrence: ExperienceRewardOccurrence,
    amount: ExactI64,
    original: Option<CharacterRevision>,
) -> Result<ExperienceCommitOutcome, CharacterProgressionError> {
    slot.commit_experience(
        session.root,
        session.authority,
        session.node,
        principal.gameplay_fence,
        progression.award_request(occurrence, amount),
        original,
    )
    .await
}

/// The three durability handles every descendant call needs, bundled to keep
/// each function's own argument count small.
pub struct DurabilitySession<'a, 'f, 's> {
    pub root: &'a DurabilityRoot,
    pub authority: &'a ReconciledCharacterAuthority<'f, 's>,
    pub node: &'a NodeIncarnationProof,
}

/// D2b entry point: compose one already-committed, already-projected
/// creature death, captured as `facts` under the runtime lock, into its loot
/// and XP descendants. No owner handle is borrowed: the caller has released
/// every channel guard before this call (§1.2). `COMBAT01-REWARD-PRINCIPALS`
/// and the principal's identity are checked before anything else runs; loot
/// and XP then always both run, independently, regardless of whether the
/// other fails. `slot` is the reward principal's revision slot, acquired
/// after the guards were released.
pub async fn settle_creature_death_rewards<const N: usize>(
    permit: &SpellLanePermit,
    facts: ProjectedCreatureDeathFacts,
    session: &DurabilitySession<'_, '_, '_>,
    slot: &mut RevisionSlot,
    input: CreatureDeathRewardInput<N>,
) -> Result<CreatureDeathRewardOutcome, CreatureDeathRewardAdmissionError> {
    settle_creature_death_rewards_inner(permit, facts, session, slot, input, None).await
}

async fn settle_creature_death_rewards_inner<const N: usize>(
    permit: &SpellLanePermit,
    facts: ProjectedCreatureDeathFacts,
    session: &DurabilitySession<'_, '_, '_>,
    slot: &mut RevisionSlot,
    input: CreatureDeathRewardInput<N>,
    corpse_source: Option<TypedDefinitionRef>,
) -> Result<CreatureDeathRewardOutcome, CreatureDeathRewardAdmissionError> {
    let principal = admit_principal(&facts, &input)?;
    let mut committed_loot = Vec::new();
    let loot = settle_loot(
        permit,
        session,
        facts.death,
        facts.corpse,
        *facts.top_damage_character.as_bytes(),
        &input.ground,
        input.corpse_item.as_ref(),
        input.loot_table_ref.as_ref(),
        &input.loot_table,
        input.inflight_loot_mints_before_this_death,
        &mut committed_loot,
        corpse_source,
        facts.bank_robbery,
        input.tutorial_corruptor.clone(),
        input.atomic_source_loot,
        input.boss_achievement,
    )
    .await;

    let xp = match &input.progression {
        Some(progression) => {
            settle_experience(
                session,
                slot,
                facts.occurrence,
                &principal,
                progression,
                input.xp_amount,
            )
            .await
        }
        None => Err(CombatDeathRewardXpError::NoProgressionBinding),
    };

    Ok(CreatureDeathRewardOutcome {
        committed_loot,
        death: facts.death,
        loot,
        xp,
    })
}

/// `COMBAT01-REWARD-PRINCIPALS`, then the single principal's fence must be
/// the captured principal's own Character, lease generation and session: an
/// authority never settles another Character's kill, and a successor session
/// of the same Character never settles its predecessor's.
fn admit_principal<const N: usize>(
    facts: &ProjectedCreatureDeathFacts,
    input: &CreatureDeathRewardInput<N>,
) -> Result<RewardPrincipal, CreatureDeathRewardAdmissionError> {
    check_reward_principal_count(input.reward_principals.len())
        .map_err(CreatureDeathRewardAdmissionError::Limit)?;
    let principal = input.reward_principals[0];
    if !facts.principal.admits(&principal.gameplay_fence) {
        return Err(CreatureDeathRewardAdmissionError::PrincipalMismatch);
    }
    Ok(principal)
}

/// CHARM-2 input of the Bestiary descendant: the dead creature's race as
/// bound from its Creature definition. The credit evidence of the death's
/// single reward principal (CHARM-0 answer 6a) comes from the captured
/// [`ProjectedCreatureDeathFacts`], never from the attacker's hit or the
/// settle time (§1.2).
#[derive(Debug, Clone)]
pub struct CreatureDeathBestiaryInput {
    /// `None` when the creature's definition carries no Bestiary block: such
    /// a creature is never counted.
    pub race: Option<BestiaryRace>,
    /// Exact native provenance required by a corpse tool for a non-Bestiary creature.
    pub corpse_source: Option<TypedDefinitionRef>,
    pub boss: Option<crate::domain::bosstiary::BosstiaryBoss>,
    /// Current owner-qualified eligibility, retained with the unresolved death.
    pub talisman: Option<crate::durability::bestiary_progress::CapturedBountyTalismanKill>,
}

impl CreatureDeathBestiaryInput {
    fn corpse_source(&self) -> Option<TypedDefinitionRef> {
        self.race.as_ref().map_or_else(
            || self.corpse_source.clone(),
            |race| {
                Some(TypedDefinitionRef {
                    family: "Creature".into(),
                    production_key: race.key().into(),
                    revision_ref: race.definition_revision().into(),
                })
            },
        )
    }
}

/// Global Animus Mastery: +2% raw species XP, plus 0.1% per ten completed
/// species, capped at another +2%. Non-mastered species receive no bonus.
#[must_use]
pub fn animus_mastery_experience(base: u64, completed: usize, species_mastered: bool) -> u64 {
    if !species_mastered {
        return base;
    }
    let bonus_basis_points = animus_mastery_bonus_basis_points(completed);
    let base = u128::from(base);
    let experience = base + base * u128::from(bonus_basis_points) / 10_000;
    u64::try_from(experience).unwrap_or(u64::MAX)
}

/// Bonus for a mastered species, expressed in basis points (100 = 1%).
#[must_use]
pub fn animus_mastery_bonus_basis_points(completed: usize) -> u16 {
    200 + (completed / 10).min(20) as u16 * 10
}

/// A kill the Bestiary descendant settled without an error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CombatBestiaryOutcome {
    /// The creature is not a Bestiary race. Nothing was written.
    NotABestiaryRace,
    /// The principal's last damage is older than the credit window, or no
    /// clocked damage of the principal was recorded. Nothing was written.
    OutsideCreditWindow,
    Recorded(BestiaryKillOutcome),
}

#[derive(Debug)]
pub enum CombatDeathRewardBestiaryError {
    /// §1.5: no progression binding is composed; nothing was written.
    NoProgressionBinding,
    Credit(BestiaryError),
    InvalidOccurrence,
    Progress(BestiaryProgressError),
}

/// Loot and XP exactly as [`settle_creature_death_rewards`] returns them,
/// plus the independent Bestiary descendant's own terminal result.
#[derive(Debug)]
pub struct CreatureDeathRewardWithBestiaryOutcome {
    pub rewards: CreatureDeathRewardOutcome,
    pub bestiary: Result<CombatBestiaryOutcome, CombatDeathRewardBestiaryError>,
    pub bosstiary: Result<bool, CharacterProgressionError>,
}

/// CHARM-2 entry point: [`settle_creature_death_rewards`] followed by one
/// more independent descendant, the Bestiary kill of the death's single
/// reward principal. It runs after loot and XP have reached their terminal
/// results, in its own Character transaction, so it never blocks, retries or
/// rolls back either of them; an admission refusal refuses all three. The
/// same held `slot` covers XP and Bestiary.
pub async fn settle_creature_death_rewards_with_bestiary<const N: usize>(
    permit: &SpellLanePermit,
    facts: ProjectedCreatureDeathFacts,
    session: &DurabilitySession<'_, '_, '_>,
    slot: &mut RevisionSlot,
    input: CreatureDeathRewardInput<N>,
    bestiary: CreatureDeathBestiaryInput,
) -> Result<CreatureDeathRewardWithBestiaryOutcome, CreatureDeathRewardAdmissionError> {
    let binding = input
        .progression
        .as_ref()
        .map(|progression| BestiaryProgressionBinding {
            context: progression.context.clone(),
            policy_revision: progression.policy_revision.clone(),
            reward_revision: progression.reward_revision.clone(),
        });
    let principal = admit_principal(&facts, &input)?;
    let rewards = settle_creature_death_rewards_inner(
        permit,
        facts,
        session,
        slot,
        input,
        bestiary.corpse_source(),
    )
    .await?;
    let boss = bestiary.boss.clone();
    let bestiary = match binding {
        Some(binding) => {
            settle_bestiary(session, slot, &facts, &principal, &binding, bestiary).await
        }
        None => Err(CombatDeathRewardBestiaryError::NoProgressionBinding),
    };
    let bosstiary = settle_bosstiary(session, slot, &facts, &principal, boss.as_ref()).await;
    Ok(CreatureDeathRewardWithBestiaryOutcome {
        rewards,
        bestiary,
        bosstiary,
    })
}

/// PARTY-XP-1: the consuming kill owner already committed all Character XP receipts in
/// one transaction. Preserve the existing independent loot and Bestiary descendants.
#[allow(clippy::too_many_arguments)]
pub async fn settle_creature_death_rewards_with_party_experience<const N: usize>(
    permit: &SpellLanePermit,
    facts: ProjectedCreatureDeathFacts,
    session: &DurabilitySession<'_, '_, '_>,
    slot: &mut RevisionSlot,
    mut input: CreatureDeathRewardInput<N>,
    bestiary: CreatureDeathBestiaryInput,
    xp: Result<ExperienceCommitOutcome, CombatDeathRewardXpError>,
) -> Result<CreatureDeathRewardWithBestiaryOutcome, CreatureDeathRewardAdmissionError> {
    let principal = admit_principal(&facts, &input)?;
    let binding = input
        .progression
        .take()
        .map(|p| BestiaryProgressionBinding {
            context: p.context,
            policy_revision: p.policy_revision,
            reward_revision: p.reward_revision,
        });
    let mut rewards = settle_creature_death_rewards_inner(
        permit,
        facts,
        session,
        slot,
        input,
        bestiary.corpse_source(),
    )
    .await?;
    rewards.xp = xp;
    let boss = bestiary.boss.clone();
    let bestiary = match binding {
        Some(binding) => {
            settle_bestiary(session, slot, &facts, &principal, &binding, bestiary).await
        }
        None => Err(CombatDeathRewardBestiaryError::NoProgressionBinding),
    };
    let bosstiary = settle_bosstiary(session, slot, &facts, &principal, boss.as_ref()).await;
    Ok(CreatureDeathRewardWithBestiaryOutcome {
        rewards,
        bestiary,
        bosstiary,
    })
}

/// Shares the Bestiary settlement's captured principal, credit window and occurrence.
/// Boss credit is independent of Bestiary membership and its saturated counters.
pub async fn settle_bosstiary(
    session: &DurabilitySession<'_, '_, '_>,
    slot: &mut RevisionSlot,
    facts: &ProjectedCreatureDeathFacts,
    principal: &RewardPrincipal,
    boss: Option<&crate::domain::bosstiary::BosstiaryBoss>,
) -> Result<bool, CharacterProgressionError> {
    if !facts.principal.admits(&principal.gameplay_fence) {
        return Err(CharacterProgressionError::AuthorityRejected);
    }
    let Some(boss) = boss else {
        return Ok(false);
    };
    let Some(last) = facts.principal_last_damage_at_ms else {
        return Ok(false);
    };
    if !(BestiaryKillCredit {
        principal_last_damage_at_ms: last,
        death_at_ms: facts.death_at_ms,
    })
    .is_credited()
    .map_err(|_| CharacterProgressionError::InvalidInput)?
    {
        return Ok(false);
    }
    let occurrence = BestiaryKillOccurrence::from_bytes(facts.occurrence)
        .map_err(|_| CharacterProgressionError::InvalidInput)?;
    let mut fence = principal.gameplay_fence;
    fence.expected_character_revision = slot
        .cursor(session.root, session.authority)
        .await
        .map_err(|error| match error {
            crate::durability::character_authority::CharacterAuthorityError::Unavailable(error) => {
                CharacterProgressionError::Unavailable(error)
            }
            _ => CharacterProgressionError::AuthorityRejected,
        })?;
    session
        .root
        .credit_bosstiary_kill_with_boost(
            session.authority,
            session.node,
            fence,
            occurrence,
            boss,
            facts.boosted_boss,
        )
        .await
}

/// The progression binding the death's XP award used; the Bestiary receipt
/// must carry the same revisions as the progression state it advances.
struct BestiaryProgressionBinding {
    context: ProgressionRevisionContext<String>,
    policy_revision: String,
    reward_revision: String,
}

/// The Bestiary write takes the slot's cursor: the revision the XP award
/// committed when it did, else the Character's current one. Its binding
/// excludes the revision, so a replay resolves at either.
async fn settle_bestiary(
    session: &DurabilitySession<'_, '_, '_>,
    slot: &mut RevisionSlot,
    facts: &ProjectedCreatureDeathFacts,
    principal: &RewardPrincipal,
    binding: &BestiaryProgressionBinding,
    input: CreatureDeathBestiaryInput,
) -> Result<CombatBestiaryOutcome, CombatDeathRewardBestiaryError> {
    let Some(race) = input.race else {
        return Ok(CombatBestiaryOutcome::NotABestiaryRace);
    };
    // An unclocked principal fails closed: no evidence, no credit.
    let Some(principal_last_damage_at_ms) = facts.principal_last_damage_at_ms else {
        return Ok(CombatBestiaryOutcome::OutsideCreditWindow);
    };
    let credit = BestiaryKillCredit {
        principal_last_damage_at_ms,
        death_at_ms: facts.death_at_ms,
    };
    if !credit
        .is_credited()
        .map_err(CombatDeathRewardBestiaryError::Credit)?
    {
        return Ok(CombatBestiaryOutcome::OutsideCreditWindow);
    }
    // The same (death, character) occurrence the XP award is keyed by, so a
    // repeated composition call replays this kill instead of adding one.
    let occurrence = BestiaryKillOccurrence::from_bytes(facts.occurrence)
        .map_err(|_| CombatDeathRewardBestiaryError::InvalidOccurrence)?;
    slot.commit_bestiary_with_talisman(
        session.root,
        session.authority,
        session.node,
        principal.gameplay_fence,
        BestiaryKillRequest {
            occurrence,
            race,
            context: binding.context.clone(),
            policy_revision: binding.policy_revision.clone(),
            reward_revision: binding.reward_revision.clone(),
        },
        input.talisman,
    )
    .await
    .map(CombatBestiaryOutcome::Recorded)
    .map_err(CombatDeathRewardBestiaryError::Progress)
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn worldchg_actual_corpse_plan_still_refuses_one_entry_over_the_corpse_capacity() {
        // An admitted source corpse may declare36slots, while this independent
        // execution budget caps actual planned loot at the corpse capacity
        // (48 since CORPSE48, owner 2026-11-17; it was 30).
        assert!(check_corpse_container_capacity(20).is_ok());
        assert!(check_corpse_container_capacity(49).is_err());
    }

    #[test]
    fn worldchg_embedded_ff_inputs_have_real_loot_rows_and_bounded_seeded_plans()
    -> std::result::Result<(), String> {
        use oteryn_gameplay_content::content::native_gameplay::test_support::activated_with_loot_tables;
        let mut identity = [1u8; 16];
        identity[6] = 0x71;
        identity[8] = 0x81;
        let world = crate::foundation::WorldId::decode(&identity).expect("world");
        let (controller, _) = activated_with_loot_tables(world, None);
        let generation = controller.active().expect("active native generation");
        let native = generation.native_gameplay().expect("native gameplay");
        let source: oteryn_gameplay_content::content::creature_reward::LootTablesSection =
            serde_json::from_slice(include_bytes!(
                "../../../../../tools/content-schema/native-gameplay/loot-tables.json"
            ))
            .expect("retained source tables");
        for (name, corpse, required, chance, count) in [
            ("demon_skeleton", 5963, 3062, 5581, 16),
            ("calamary", 13853, 3581, 122700, 1),
            ("seacrest_serpent", 21893, 21747, 69559, 20),
        ] {
            let creature = format!("oteryn:creature.{name}");
            let row = native
                .reward_table()
                .row(&creature)
                .expect("source corpse and entire native loot closure must settle");
            let corpse_item = row
                .corpse_item
                .as_ref()
                .ok_or_else(|| format!("{creature}: actual source corpse required"))?;
            let loot_table_ref = row
                .loot_table_ref
                .as_ref()
                .ok_or_else(|| format!("{creature}: actual source loot table required"))?;
            assert_eq!(
                corpse_item.production_key,
                format!("oteryn:item.tibia.i{corpse}")
            );
            assert!(
                native
                    .item_policy(&corpse_item.production_key, &corpse_item.revision_ref)
                    .expect("native corpse")
                    .record()
                    .admission
                    .materializable
            );
            let retained = source
                .tables
                .iter()
                .find(|table| table.identity.key == format!("oteryn:loot.creature.{name}"))
                .expect("retained table");
            assert_eq!(row.loot_table.entries.len(), count);
            assert_eq!(row.loot_table.entries.len(), retained.entries.len());
            for (entry, original) in row.loot_table.entries.iter().zip(&retained.entries) {
                assert_eq!(entry.item.production_key, original.item.key);
                assert_eq!(entry.min_count, original.min_count);
                assert_eq!(entry.max_count, original.max_count);
                assert_eq!(entry.probability_ppm, original.probability_ppm);
                assert!(entry.details.children.is_empty());
                assert!(
                    native
                        .item_policy(&entry.item.production_key, &entry.item.revision_ref)
                        .expect("entire loot Item closure")
                        .record()
                        .admission
                        .materializable
                );
            }
            let required_key = format!("oteryn:item.tibia.i{required}");
            let target = row
                .loot_table
                .entries
                .iter()
                .find(|entry| entry.item.production_key == required_key)
                .expect("required input drop");
            assert_eq!(target.probability_ppm, Some(chance));
            assert!(target.details.stackable);
            // The actual source table has at most20flat outputs. Preserve its RNG,
            // chances and quantities; find an ordinary bounded seed that drops the input.
            assert!(check_corpse_container_capacity(count).is_ok());
            let mut observed = false;
            for seed in 0..8192u32 {
                let key = LootPlanDeathKey::new([1; 16], [2; 16], 1, seed, 1);
                let plan = plan_creature_loot(key, loot_table_ref, &row.loot_table)
                    .expect("unchanged native loot planner");
                let top_level = plan
                    .entries
                    .iter()
                    .filter(|entry| entry.parent.is_none())
                    .count();
                assert!(top_level <= count);
                assert!(check_corpse_container_capacity(top_level).is_ok());
                if plan
                    .entries
                    .iter()
                    .any(|entry| entry.item.production_key == required_key && entry.quantity > 0)
                {
                    observed = true;
                    break;
                }
            }
            assert!(
                observed,
                "bounded ordinary source seed must produce {required_key}"
            );
        }
        // Full source decay closure stays materializable; source cap36 is never clamped.
        for id in [
            3583, 5963, 3990, 4103, 4104, 13853, 13854, 13855, 13856, 21893, 21894, 21895, 21896,
        ] {
            assert!(
                native
                    .item_policy(&format!("oteryn:item.tibia.i{id}"), "definition-r1")
                    .expect("native source decay closure")
                    .record()
                    .admission
                    .materializable
            );
        }
        let seacrest = source
            .items
            .iter()
            .find(|facts| facts.item.key == "oteryn:item.tibia.i21893")
            .expect("source corpse facts");
        assert_eq!(seacrest.container_capacity, Some(36));
        assert!(check_corpse_container_capacity(36).is_ok());
        assert!(check_corpse_container_capacity(49).is_err());
        Ok(())
    }

    #[test]
    fn animus_large_valid_experience_keeps_full_bonus_before_division() {
        let base = 1_000_000_000_000_000_000;
        assert_eq!(
            animus_mastery_experience(base, 0, true),
            1_020_000_000_000_000_000
        );
        assert_eq!(
            animus_mastery_experience(base, 10, true),
            1_021_000_000_000_000_000
        );
        assert_eq!(
            animus_mastery_experience(base, 200, true),
            1_040_000_000_000_000_000
        );
        assert_eq!(animus_mastery_experience(base, 200, false), base);
        assert_eq!(
            animus_mastery_experience(u64::MAX, usize::MAX, true),
            u64::MAX
        );
    }

    #[test]
    fn animus_multiplier_is_species_scoped_steps_and_caps() {
        assert_eq!(animus_mastery_experience(10_000, 200, false), 10_000);
        assert_eq!(animus_mastery_experience(10_000, 0, true), 10_200);
        assert_eq!(animus_mastery_experience(10_000, 9, true), 10_200);
        assert_eq!(animus_mastery_experience(10_000, 10, true), 10_210);
        assert_eq!(animus_mastery_experience(10_000, 200, true), 10_400);
        assert_eq!(animus_mastery_experience(10_000, 2_000, true), 10_400);
    }

    #[test]
    fn reward_principal_count_accepts_one_and_rejects_zero_or_two() {
        assert!(check_reward_principal_count(1).is_ok());
        assert_eq!(
            check_reward_principal_count(0),
            Err(CombatResourceLimitError::RewardPrincipalsExceeded)
        );
        assert_eq!(
            check_reward_principal_count(2),
            Err(CombatResourceLimitError::RewardPrincipalsExceeded)
        );
    }

    #[test]
    fn inflight_loot_mint_capacity_accepts_exact_ceiling_and_rejects_one_over() {
        assert!(check_inflight_loot_mint_capacity(48, 16).is_ok());
        assert_eq!(
            check_inflight_loot_mint_capacity(49, 16),
            Err(CombatResourceLimitError::InflightLootMintsPerScopeExceeded)
        );
        assert_eq!(
            check_inflight_loot_mint_capacity(64, 1),
            Err(CombatResourceLimitError::InflightLootMintsPerScopeExceeded)
        );
        assert!(check_inflight_loot_mint_capacity(0, 64).is_ok());
        assert_eq!(
            check_inflight_loot_mint_capacity(usize::MAX, 1),
            Err(CombatResourceLimitError::InflightLootMintsPerScopeExceeded)
        );
    }

    #[test]
    fn corpse_plans_of_thirty_one_to_forty_eight_entries_fit_the_corpse() {
        // CORPSE48 (owner 2026-11-17): Tibia Global corpses hold 48 entries
        // (Canary items.xml containersize=48); hellgorak's base table reaches 48.
        for entries in 31..=48 {
            assert_eq!(
                check_corpse_container_capacity(entries),
                Ok(()),
                "{entries}"
            );
        }
        assert_eq!(
            check_corpse_container_capacity(49),
            Err(CombatResourceLimitError::CorpseContainerEntriesExceeded)
        );
    }

    #[test]
    fn corpse_container_capacity_limits_direct_entries() {
        // W22a's total plan includes descendants. Direct corpse entries still
        // obey SUMMER decision 20's capacity, independently of that plan ceiling.
        assert_eq!(
            check_corpse_container_capacity(
                oteryn_gameplay_items::loot_plan::COMBAT01_LOOT_PLAN_ITEMS_MAX
            ),
            Err(CombatResourceLimitError::CorpseContainerEntriesExceeded)
        );
        // CORPSE48 (owner 2026-11-17): the accepted bound is 48 (it was 30).
        assert_eq!(GAMEITEM01_CORPSE_CONTAINER_ENTRIES_MAX, 48);
        assert!(check_corpse_container_capacity(0).is_ok());
        assert!(check_corpse_container_capacity(GAMEITEM01_CORPSE_CONTAINER_ENTRIES_MAX).is_ok());
        assert_eq!(
            check_corpse_container_capacity(GAMEITEM01_CORPSE_CONTAINER_ENTRIES_MAX + 1),
            Err(CombatResourceLimitError::CorpseContainerEntriesExceeded)
        );
    }

    #[test]
    fn the_captured_principal_admits_only_its_own_lease_and_session() {
        use crate::foundation::{
            ChannelId, CombatDeathFixture, ConnectionGeneration, RuntimeScopeRefV1,
            ScopeOwnershipGeneration, WorldId,
        };

        fn id(seed: u8) -> [u8; 16] {
            [
                seed, 2, 3, 4, 5, 6, 0x70, 8, 0x80, 10, 11, 12, 13, 14, 15, seed,
            ]
        }

        let world = WorldId::decode(&id(1)).expect("world");
        let channel = ChannelId::decode(&id(2)).expect("channel");
        let generation = ScopeOwnershipGeneration::new(1).expect("generation");
        let actor = CombatDeathFixture::new(world, channel, generation)
            .expect("fixture")
            .actor();
        let session = GameSessionId::decode(&id(50)).expect("session");
        let fence = CurrentCharacterGameplayFence {
            character_id: crate::domain::CharacterId::from_bytes(id(41)).expect("character"),
            game_session_id: session,
            connection_generation: ConnectionGeneration::new(1).expect("connection"),
            character_lease_generation: 3,
            runtime_scope: RuntimeScopeRefV1::channel(world, channel),
            scope_ownership_generation: generation,
            expected_character_revision: CharacterRevision::new(1).expect("revision"),
        };
        let principal = CapturedRewardPrincipal {
            character: CharacterId::decode(&id(41)).expect("character"),
            lease_generation: 3,
            session,
            actor,
        };
        assert!(principal.admits(&fence));
        // A successor lease or session of the same Character never matches.
        let successor_lease = CurrentCharacterGameplayFence {
            character_lease_generation: 4,
            ..fence
        };
        assert!(!principal.admits(&successor_lease));
        let successor_session = CurrentCharacterGameplayFence {
            game_session_id: GameSessionId::decode(&id(51)).expect("session"),
            ..fence
        };
        assert!(!principal.admits(&successor_session));
        let other_character = CurrentCharacterGameplayFence {
            character_id: crate::domain::CharacterId::from_bytes(id(42)).expect("character"),
            ..fence
        };
        assert!(!principal.admits(&other_character));
    }

    #[test]
    fn instance_ground_placement_preserves_the_native_death_namespace() {
        use crate::foundation::{
            ChannelId, CombatDeathFixture, RuntimeScopeRefV1, ScopeOwnershipGeneration, WorldId,
        };
        let id = |seed| {
            [
                seed, 2, 3, 4, 5, 6, 0x70, 8, 0x80, 10, 11, 12, 13, 14, 15, seed,
            ]
        };
        let world = WorldId::decode(&id(1)).expect("world");
        let instance = RuntimeScopeRefV1::instance(world, id(2)).expect("Instance");
        let channel =
            RuntimeScopeRefV1::channel(world, ChannelId::decode(&id(2)).expect("Channel"));
        let ground = DeathGroundContext {
            boss_spawn: None,
            map_revision: "map-1".into(),
            content_revision: "content-1".into(),
            ruleset_revision: "ruleset-1".into(),
            sim_revision: "sim-1".into(),
            native_room_placement_context: b"room".to_vec(),
        };
        let placed = |scope| {
            let mut fixture = CombatDeathFixture::new_for_scope(
                scope,
                ScopeOwnershipGeneration::new(1).expect("generation"),
            )
            .expect("physical carrier");
            fixture
                .strike("fixture:scoped-ground.strike", CombatDeathFixture::HEALTH)
                .expect("lethal strike");
            let (death, at) = fixture.project_death().expect("physical death");
            let placement = ground_placement(death, at, &ground);
            assert_eq!(placement, ground_placement(death, at, &ground));
            placement
        };
        let instance = placed(instance);
        let channel = placed(channel);
        assert_eq!(instance.corpse_ref.len(), 53);
        assert_eq!(instance.corpse_ref[0], 2);
        assert_eq!(channel.corpse_ref.len(), 52);
        assert_eq!(instance.spatial_position, channel.spatial_position);
        assert_ne!(instance.corpse_ref, channel.corpse_ref);
    }

    #[test]
    fn ground_placement_differs_between_distinct_deaths_and_matches_for_replay() {
        use crate::foundation::{ChannelId, CombatDeathFixture, ScopeOwnershipGeneration, WorldId};

        fn id(seed: u8) -> [u8; 16] {
            [
                seed, 2, 3, 4, 5, 6, 0x70, 8, 0x80, 10, 11, 12, 13, 14, 15, seed,
            ]
        }

        fn death_key(channel: u8) -> CreatureDeathOccurrenceKey {
            let mut fixture = CombatDeathFixture::new(
                WorldId::decode(&id(1)).expect("world"),
                ChannelId::decode(&id(channel)).expect("channel"),
                ScopeOwnershipGeneration::new(1).expect("generation"),
            )
            .expect("fixture");
            fixture
                .strike(
                    "fixture:death-reward-tests.strike",
                    CombatDeathFixture::HEALTH,
                )
                .expect("lethal strike");
            fixture.project_death().expect("projected death").0
        }

        let death_a = death_key(2);
        let death_b = death_key(3);
        let corpse = MovementLocalPosition {
            x: 3,
            y: 4,
            floor: 5,
        };
        let ground = DeathGroundContext {
            boss_spawn: None,
            map_revision: "map-1".into(),
            content_revision: "content-1".into(),
            ruleset_revision: "ruleset-1".into(),
            sim_revision: "sim-1".into(),
            native_room_placement_context: b"room".to_vec(),
        };
        // Existing Channel replay identity retains its original byte framing.
        let placement_a = ground_placement(death_a, corpse, &ground);
        let placement_b = ground_placement(death_b, corpse, &ground);
        assert_ne!(placement_a.corpse_ref, placement_b.corpse_ref);
        let replayed = ground_placement(death_a, corpse, &ground);
        assert_eq!(placement_a, replayed);
    }
}
