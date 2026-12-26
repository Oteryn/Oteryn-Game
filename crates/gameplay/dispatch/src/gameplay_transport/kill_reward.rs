//! ARCH-KILL-REWARD-LOGOUT-1 §1.3: the Channel's unsettled creature kills. A lethal arm (auto
//! attack, committed cast, fired spell timer) projects the death, captures its facts under the
//! runtime lock and appends one entry; the production drain settles entries in death-admission
//! order after every channel guard is released (§1.2). Shared Task Board completion can affect
//! the next principal's talisman, so a later death cannot pass an unresolved earlier death.
//!
//! Lock order: `runtime → spell_states → attack`, then the queue's own mutex, which is never held
//! across an await. No channel guard is held while a revision slot is acquired or any durable
//! call runs, nor across a terminal release transaction.
//!
//! §1.3 release handshake: a terminal release drains earlier entries, seals its principal
//! identity `(GameSessionId, lease generation)` as `releasing` once the queue holds none, and
//! moves the mark to `committing` just before it sends the transaction. An append for a marked
//! principal is parked under the mark with the mark's phase at that moment.

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct PrimalEntry {
    creature: String,
    #[serde(rename = "minimum_players")]
    _minimum_players: serde::de::IgnoredAny,
    #[serde(rename = "maximum_players")]
    _maximum_players: serde::de::IgnoredAny,
    #[serde(rename = "minimum_level")]
    _minimum_level: serde::de::IgnoredAny,
    #[serde(rename = "time_limit_ms")]
    _time_limit_ms: serde::de::IgnoredAny,
    #[serde(rename = "after_kill_ms")]
    _after_kill_ms: serde::de::IgnoredAny,
}

// A malformed embedded record is a build defect.
#[allow(clippy::expect_used)]
static PRIMAL_ENTRY: std::sync::LazyLock<PrimalEntry> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../content/encounters/primal-entry.json"
    ))
    .expect("invalid embedded encounters/primal-entry.json")
});

#[cfg(test)]
#[test]
fn loads_primal_entry() {
    assert!(!PRIMAL_ENTRY.creature.is_empty());
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct DeathCreatures {
    #[serde(rename = "outburst")]
    _outburst: serde::de::IgnoredAny,
    #[serde(rename = "aspect_of_power")]
    _aspect_of_power: serde::de::IgnoredAny,
    #[serde(rename = "necromantic_focus")]
    _necromantic_focus: serde::de::IgnoredAny,
    soul_cage: String,
    #[serde(rename = "vemiath")]
    _vemiath: serde::de::IgnoredAny,
    #[serde(rename = "chagorz")]
    _chagorz: serde::de::IgnoredAny,
    bakragore: String,
    #[serde(rename = "mounted_thorn_knight")]
    _mounted_thorn_knight: serde::de::IgnoredAny,
    #[serde(rename = "the_shielded_thorn_knight")]
    _the_shielded_thorn_knight: serde::de::IgnoredAny,
    #[serde(rename = "charging_outburst")]
    _charging_outburst: serde::de::IgnoredAny,
    #[serde(rename = "charged_anomaly")]
    _charged_anomaly: serde::de::IgnoredAny,
    #[serde(rename = "disgusting_ooze")]
    _disgusting_ooze: serde::de::IgnoredAny,
    #[serde(rename = "bone_capsule")]
    _bone_capsule: serde::de::IgnoredAny,
    #[serde(rename = "possessed_tree")]
    _possessed_tree: serde::de::IgnoredAny,
    #[serde(rename = "minion_of_gaz_haragoth")]
    _minion_of_gaz_haragoth: serde::de::IgnoredAny,
    #[serde(rename = "corrupted_soul")]
    _corrupted_soul: serde::de::IgnoredAny,
    #[serde(rename = "transition")]
    _transition: serde::de::IgnoredAny,
    #[serde(rename = "vortex")]
    _vortex: serde::de::IgnoredAny,
    #[serde(rename = "sealed")]
    _sealed: serde::de::IgnoredAny,
    #[serde(rename = "opened")]
    _opened: serde::de::IgnoredAny,
    #[serde(rename = "action")]
    _action: serde::de::IgnoredAny,
}

// A malformed embedded record is a build defect.
#[allow(clippy::expect_used)]
static DEATH_CREATURES: std::sync::LazyLock<DeathCreatures> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../content/encounters/source-death-creatures.json"
    ))
    .expect("invalid embedded encounters/source-death-creatures.json")
});

#[cfg(test)]
#[test]
fn loads_death_creatures() {
    assert!(!DEATH_CREATURES.bakragore.is_empty());
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct CradleRoles {
    #[serde(rename = "source")]
    _source: serde::de::IgnoredAny,
    #[serde(rename = "posts")]
    _posts: serde::de::IgnoredAny,
    #[serde(rename = "cage")]
    _cage: serde::de::IgnoredAny,
    roles: [(String, u32); 5],
    #[serde(rename = "doctor")]
    _doctor: serde::de::IgnoredAny,
    #[serde(rename = "container_shell")]
    _container_shell: serde::de::IgnoredAny,
    #[serde(rename = "bars")]
    _bars: serde::de::IgnoredAny,
    #[serde(rename = "goo")]
    _goo: serde::de::IgnoredAny,
    #[serde(rename = "container")]
    _container: serde::de::IgnoredAny,
    #[serde(rename = "phase")]
    _phase: serde::de::IgnoredAny,
}

// A malformed embedded record is a build defect.
#[allow(clippy::expect_used)]
static CRADLE: std::sync::LazyLock<CradleRoles> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../content/encounters/cradle.json"
    ))
    .expect("invalid embedded encounters/cradle.json")
});

#[cfg(test)]
#[test]
fn loads_cradle() {
    assert!(!CRADLE.roles[0].0.is_empty());
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct DeathRewards {
    tutorial: String,
    tutorial_mints: usize,
    portal_roll: [u32; 2],
    library_roster: Vec<String>,
    outfit_grant: [String; 2],
    quest_remains: Vec<String>,
    berry_item: u32,
    berry_count: u32,
}

// A malformed embedded record is a build defect.
#[allow(clippy::expect_used)]
static REWARDS: std::sync::LazyLock<DeathRewards> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../content/loot/death-rewards.json"
    ))
    .expect("invalid embedded loot/death-rewards.json")
});

#[cfg(test)]
#[test]
fn loads_rewards() {
    assert!(REWARDS.berry_count > 0 && REWARDS.portal_roll[0] <= REWARDS.portal_roll[1]);
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct SpawnCohorts {
    mage: String,
    voice_prefix: String,
    wave_prefix: String,
    thornfire_prefix: String,
    waves: [u8; 2],
    #[serde(rename = "servant")]
    _servant: String,
    #[serde(rename = "voice_respawn_ms")]
    _voice_respawn_ms: u64,
    #[serde(rename = "mummy_respawn_ms")]
    _mummy_respawn_ms: u64,
}

// A malformed embedded record is a build defect.
#[allow(clippy::expect_used)]
static COHORTS: std::sync::LazyLock<SpawnCohorts> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../content/encounters/raids/world-change-spawns.json"
    ))
    .expect("invalid embedded encounters/raids/world-change-spawns.json")
});

#[cfg(test)]
#[test]
fn loads_cohorts() {
    assert!(
        COHORTS.waves[0] <= COHORTS.waves[1] && COHORTS.mage.starts_with(&COHORTS.voice_prefix)
    );
}

use crate::durability::{
    DurabilityError, character_authority::CharacterAuthorityError, item_use::ItemUseError,
};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

#[cfg(test)]
use tokio::sync::Mutex as AsyncMutex;

#[cfg(test)]
tokio::task_local! {
    static CAST_REWARD_CHECKOUT: std::cell::RefCell<Option<Arc<(tokio::sync::Notify, tokio::sync::Notify)>>>;
}

use crate::combat::{
    CapturedRewardPrincipal, CombatBestiaryOutcome, CombatDeathRewardBestiaryError,
    CombatDeathRewardLootError, CombatDeathRewardXpError, CommittedCorpseLoot,
    CreatureDeathBestiaryInput, CreatureDeathRewardAdmissionError, CreatureDeathRewardInput,
    CreatureDeathRewardWithBestiaryOutcome, DeathGroundContext, DurabilitySession,
    ProjectedCreatureDeathFacts, RewardPrincipal, animus_mastery_experience,
    capture_projected_death_facts, check_inflight_loot_mint_capacity, loot_plan_seed,
    plan_creature_loot, settle_creature_death_rewards_with_bestiary,
    settle_creature_death_rewards_with_party_experience,
};
use crate::content::character_progression_content::CHARACTER_EXPERIENCE_TABLE_LEVELS;
use crate::content::creature_reward::{CreatureRewardRow, CreatureRewardTable};
use crate::crystal_death_composition::DeathOutfitGrant;
use crate::durability::account_achievement::{
    BossDeathAchievementRecipient, BossDeathAchievementWork, BossDeathAchievements,
};
use crate::durability::bestiary_progress::{BestiaryKillOutcome, BestiaryProgressError};
use crate::durability::character_progression::CharacterProgressionError;
use crate::durability::cyclopedia_tracker::TrackerKind;
use crate::durability::item_mint::ItemMintError;
use crate::foundation::runtime_actor_spell_types::CombatBatchReceipt;
use {
    crate::foundation::{
        ChannelRuntimeV1, CreatureDeathOccurrenceKey, ExactActorRef, GameSessionId,
    },
    oteryn_gameplay_domain::domain::carrier_values::CarrierError,
};

use super::attack::ChannelAttackStates;
use super::{ComposedFreshAdmission, operator_event};
use list_experience::{ExperienceRoute, FromMemory};
use list_kill::CorpseRoute;

#[path = "boss_reward_contribution.rs"]
mod boss_reward_contribution;
#[path = "boss_reward_settlement.rs"]
mod boss_reward_settlement;
mod list_experience;
mod list_kill;
pub(super) mod loot_notice;
mod orc_sam_backpack;
pub(super) use boss_reward_contribution::FrozenBossParticipant;
pub(super) use boss_reward_settlement::personal_death_id;

#[cfg(test)]
#[allow(
    clippy::expect_used,
    reason = "unit fixtures construct valid proficiency shapes"
)]
#[path = "proficiency_kill_tests.rs"]
mod proficiency_kill_tests;

fn apply_hunting_stamina_to_loot(
    loot_table: &mut crate::combat::LootTableDefinition,
    stamina_minutes: Option<u16>,
) {
    if stamina_minutes
        .is_some_and(|minutes| !oteryn_gameplay_characters::stamina::hunting_loot_allowed(minutes))
    {
        loot_table.entries.clear();
        if matches!(
            loot_table.algorithm,
            crate::combat::LootSelectionAlgorithm::DailyBoosted { .. }
        ) {
            // The boosted prefix described the cleared entries, not later corpse drops.
            loot_table.algorithm = crate::combat::LootSelectionAlgorithm::IndependentBernoulliPpm;
        }
        // No ordinary roll remains; death guarantees are appended afterward.
        loot_table.algorithm = crate::combat::LootSelectionAlgorithm::IndependentBernoulliPpm;
    }
}

/// A completed Bestiary entry makes its Charm reward available immediately. Reconciled
/// receipts also mark the title projection, so recovery cannot lose Beastly/class unlocks.
fn bestiary_completion_affects_titles(outcome: &BestiaryKillOutcome) -> bool {
    match outcome {
        BestiaryKillOutcome::Committed(kill) | BestiaryKillOutcome::AlreadyCommitted(kill) => {
            kill.kill_count_before < kill.final_kill_threshold
                && kill.kill_count_after >= kill.final_kill_threshold
        }
        BestiaryKillOutcome::Saturated { .. } => false,
    }
}

/// KILLRW-RL-01: queued plus in-flight unsettled kills of one Channel.
pub const KILLRW_RL_01_UNSETTLED_ENTRIES_PER_CHANNEL_MAX: usize = 64;
/// How long the settlement steps of one combat refresh wait for a busy holder. One settlement
/// takes some twenty passes, so it must fit; a cast waits 1 s for the lane a settlement holds.
pub(super) const KILL_REWARD_TURN: std::time::Duration = std::time::Duration::from_millis(750);

type BossSlotBonuses = Vec<([u8; 16], u16)>;

#[derive(Debug)]
struct PreparedKillExperience {
    creature: String,
    character: [u8; 16],
    base: i64,
    event_rate: u32,
    amount: oteryn_simulation_determinism::ExactI64,
}

#[derive(Debug)]
struct PreparedKillLoot {
    table: crate::combat::LootTableDefinition,
    tutorial: Option<crate::durability::tutorial_corruptor::TutorialCorruptorClaim>,
}

/// One captured kill awaiting its settle.
#[derive(Debug, Clone)]
pub struct PendingKillSettlement {
    pub(super) world_encounter:
        Option<crate::durability::world_event::changes::encounters::EncounterDeath>,
    mummy_death: Option<crate::durability::world_event::changes::counters::ordered_use::MummyDeath>,
    pub(super) seasonal_boss: Option<crate::durability::world_event::changes::seasonal::BossDeath>,
    pub(super) spider_death: Option<crate::durability::world_event::changes::variants::SpiderDeath>,
    pub(super) world_change: Option<(
        u64,
        crate::durability::world_event::changes::counters::CreditEvent,
    )>,
    pub facts: ProjectedCreatureDeathFacts,
    pub creature: String,
    pub row: Option<Arc<CreatureRewardRow>>,
    // Retained at the same boundary as the row, including deferred type changes.
    world_loot_exclusion: Option<&'static str>,
    /// Crystal player.cpp:6584-6607: Soulpit stack-40 XP has no ordinary loot binding.
    pub(super) soulpit_experience: Option<oteryn_simulation_determinism::ExactI64>,
    /// Source-qualified encounter XP retained without granting corpse/loot admission.
    pub(super) encounter_experience: Option<oteryn_simulation_determinism::ExactI64>,
    /// A queued source onDeath must freeze its actual drop type before this
    /// entry can reserve loot capacity or start any durable settlement.
    source_death_pending: bool,
    /// Scheduled multipliers sampled at the source task BEGIN, before handlers.
    source_drop_rates: Option<oteryn_gameplay_foundation::scheduled_events::EventRates>,
    /// The copied Quest callback and ordinary drain must replay the same XP input.
    prepared_experience: Arc<OnceLock<PreparedKillExperience>>,
    /// Where the experience of this death goes, chosen before anything of it is written.
    experience_route: Arc<OnceLock<ExperienceRoute>>,
    /// The effective table and one-shot claim are frozen before the first MINT attempt.
    prepared_loot: Arc<OnceLock<PreparedKillLoot>>,
    /// Why the corpse holds further rolls, in the words of its loot report.
    pub(super) loot_words: Arc<loot_notice::LootWords>,
    /// The corpse waits in the list of the Channel. A repeated settle goes on with it.
    recorded_corpse: Arc<OnceLock<crate::combat::RecordedCorpseLoot>>,
    boss_clock_settled: Arc<OnceLock<()>>,
    boss_clock_only: bool,
    source_completion: Option<
        oteryn_gameplay_entities::carrier::native_source_death::SourceCreatureDeathCompletion,
    >,
    pub bosstiary_only: Option<crate::domain::bosstiary::BosstiaryBoss>,
    pub(super) boss_slot_bonuses: Arc<OnceLock<BossSlotBonuses>>,
    /// Capability 492: each reward recipient's Moonsilver pity bonus (permille of base),
    /// read once before the personal roll so a settlement retry re-plans the same items.
    pub(super) boss_pity: Arc<OnceLock<BossSlotBonuses>>,
    pub(super) boss_reward_plan:
        Arc<OnceLock<crate::durability::boss_encounter::reward_chest::BossDeathAtomicPlan>>,
    pub ground: DeathGroundContext,
    /// The killed actor whose committed corpse projection the minted corpse
    /// Item binds to (MAP-ITEM-REF-1 Part B, D607).
    pub target: ExactActorRef,
    pub activity_observed_at: Option<oteryn_simulation_determinism::SemanticTimeMicros>,
    pub activity_at_death:
        Option<Vec<oteryn_gameplay_social_rules::shared_experience::SharedExperienceActivity>>,
    pub damage_shares: Vec<crate::foundation::RewardDamageShare>,
    death_outfit_grant: Option<DeathOutfitGrant>,
    boss_achievements: Option<Arc<BossAchievementSettlement>>,
    death_outfit: Option<Arc<DeathOutfit>>,
    /// PREY-DIFF: freeze selection and access on the lethal turn; retries must not
    /// re-evaluate a later Premium state or attribute this kill to a successor.
    pub(super) prey_checkpoint: Option<crate::durability::prey::PreyCheckpoint>,
    pub(super) forge: Option<ForgeDeath>,
    /// Special drops frozen at death and added after ordinary loot modifiers.
    corpse_bonus_loot: Option<Arc<CorpseBonusLoot>>,
    /// Frozen callback facts survive corpse replay and actor-slot reuse.
    pub(super) echo: Option<super::echo_warden::rewards::EchoDeathReward>,
    pub(super) callback_loot: Vec<crate::combat::LootDefinitionRef>,
    /// The first prepared tutorial table survives retries and retained-corpse replay.
    pub(super) tutorial_loot: Arc<OnceLock<crate::domain::loot_data::LootTableDefinition>>,
    /// The actual copied Bakragore handler freezes one source draw before its
    /// ACK; the ordinary corpse writer remains the sole physical loot owner.
    pub(super) source_callback_loot: Option<crate::durability::item_mint::BakragoreDeathLoot>,
    /// Frozen under the existing party/Character locks before the first commit attempt.
    /// Clones and a requeued entry retain the original recipients and occurrence IDs.
    pub(super) task_board_recipients: Arc<OnceLock<Vec<TaskBoardKillRecipient>>>,
    /// Keep the completing death's loot bonus across partial settlement retries.
    talisman: Arc<OnceLock<crate::durability::bestiary_progress::CapturedBountyTalismanKill>>,
    /// W03: complete contribution census and original loot pin captured on the lethal turn.
    pub(super) boss_reward: Option<boss_reward_contribution::FrozenBossDeath>,
    /// Nonreward Instance death metadata captured before releasing the lethal turn.
    pub(super) activity_death: Option<CapturedActivityDeath>,
    pub(super) grizzly: Option<Arc<super::grizzly_kills::FrozenGrizzlyDeath>>,
    pub(super) objectives: Option<Arc<Vec<super::quest_kill_objectives::CapturedObjective>>>,
    /// §1.5: `no_progression_binding` is logged once per death.
    no_progression_logged: bool,
}

#[derive(Debug)]
struct CorpseBonusLoot {
    sliver: Option<crate::combat::LootTableEntry>,
    gems: Vec<(crate::combat::LootDefinitionRef, u32)>,
    // The mint causes and placement slots must replay after a partial settle.
    prepared: OnceLock<crate::combat::LootTableDefinition>,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct TaskBoardKillRecipient {
    pub fence: crate::durability::character_progression::CurrentCharacterGameplayFence,
    pub occurrence: [u8; 16],
    /// Memory knows that no task of the board wants this kill, so there is nothing to write.
    pub unwanted: bool,
}

/// Carrier floors use the positive spawn-floor convention; map overlay floors are separate.
pub(super) fn world_change_credits(
    creature: &str,
    position: crate::foundation::MovementLocalPosition,
) -> Vec<(
    crate::durability::world_event::changes::counters::CounterKind,
    crate::durability::world_event::changes::counters::Credit,
)> {
    crate::durability::world_event::changes::counters::bindings()
        .map(|bindings| bindings.credits(creature, (position.x, position.y, position.floor)))
        .unwrap_or_default()
}

/// A native death's authored creature identity and first observed wall clock.
/// The existing kill queue retains this beside the sealed death occurrence.
#[derive(Debug, Clone)]
pub(super) struct CapturedActivityDeath {
    pub(super) creature: String,
    pub(super) died_at_unix_ms: i64,
    observed_at: Option<oteryn_simulation_determinism::SemanticTimeMicros>,
    pub(super) protected_survivors: Option<bool>,
}

pub(super) fn cradle_boss() -> &'static str {
    &CRADLE.roles[0].0
}
pub(super) fn soul_cage() -> &'static str {
    &DEATH_CREATURES.soul_cage
}

/// Closed native progression consumers. Missing loot never admits arbitrary XP.
pub(super) fn tracks_native_progression(creature: &str) -> bool {
    oteryn_gameplay_quests::quest::soul_war::SoulWarBoss::from_creature(creature).is_some()
        || oteryn_gameplay_quests::quest::rotten_blood::RottenBloodBoss::from_creature_key(creature)
            .is_some()
        || creature == PRIMAL_ENTRY.creature
        || creature == oteryn_gameplay_quests::quest::source_deaths::ARBAZILOTH_ENRAGED
}

impl PendingKillSettlement {
    /// The corpse that players see and that the settle does not commit.
    pub(super) fn recorded_corpse(&self) -> Option<&crate::combat::RecordedCorpseLoot> {
        self.recorded_corpse.get()
    }

    /// A transaction is about to write the experience of this death. `false`: the list has it, and
    /// nothing may be written. A death that was here once is never put into the list, whatever
    /// became of the transaction.
    pub(super) fn commits_experience(&self) -> bool {
        matches!(
            self.experience_route
                .get_or_init(|| ExperienceRoute::Commit),
            ExperienceRoute::Commit
        )
    }

    fn corpse_bonus_mint_count(&self) -> usize {
        self.corpse_bonus_loot.as_ref().map_or(0, |loot| {
            loot.gems.len() + usize::from(loot.sliver.is_some())
        })
    }

    pub(super) fn has_boss_achievement_work(&self) -> bool {
        self.boss_achievements.is_some()
    }

    fn has_corpse(&self) -> bool {
        self.row
            .as_ref()
            .is_some_and(|row| row.corpse_item.is_some())
    }

    pub(super) async fn retain_boss_achievements(
        &self,
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        skips_corpse: bool,
    ) -> Result<(), crate::durability::DurabilityError> {
        if (skips_corpse || !self.has_corpse())
            && let Some(achievement) = self.boss_achievements.as_ref()
        {
            achievement.work.retain(tx, self.facts.death).await?;
        }
        Ok(())
    }

    pub(super) fn experience(&self) -> Option<oteryn_simulation_determinism::ExactI64> {
        self.soulpit_experience
            .or_else(|| self.row.as_ref().map(|row| row.xp_amount))
            .or(self.encounter_experience)
    }
    pub(super) fn event_experience_rate(&self) -> u32 {
        self.source_drop_rates.map_or(
            oteryn_gameplay_foundation::scheduled_events::NEUTRAL_RATE,
            |rates| rates.experience,
        )
    }

    pub(super) fn base_experience(&self) -> Option<i64> {
        self.experience().map(|amount| amount.get())
    }

    #[cfg(test)]
    pub(super) fn captured_talisman(
        &self,
    ) -> Option<&crate::durability::bestiary_progress::CapturedBountyTalismanKill> {
        self.talisman.get()
    }

    pub(super) fn for_bosstiary(
        facts: ProjectedCreatureDeathFacts,
        boss: crate::domain::bosstiary::BosstiaryBoss,
        ground: DeathGroundContext,
        target: ExactActorRef,
        observed_at: Option<oteryn_simulation_determinism::SemanticTimeMicros>,
    ) -> Self {
        Self::without_materialization(
            facts,
            boss.key.clone(),
            Some(boss),
            ground,
            target,
            observed_at,
        )
    }

    /// Q11=B: an accepted native death may owe Grizzly progress even when its
    /// canonical corpse cannot be materialized. The existing queue still owns
    /// capacity, replay, terminal release and the exact corpse projection pin.
    fn without_materialization(
        facts: ProjectedCreatureDeathFacts,
        creature: String,
        bosstiary_only: Option<crate::domain::bosstiary::BosstiaryBoss>,
        ground: DeathGroundContext,
        target: ExactActorRef,
        observed_at: Option<oteryn_simulation_determinism::SemanticTimeMicros>,
    ) -> Self {
        Self {
            facts,
            creature,
            row: None,
            world_loot_exclusion: None,
            soulpit_experience: None,
            encounter_experience: None,
            bosstiary_only,
            boss_slot_bonuses: Arc::new(OnceLock::new()),
            boss_pity: Arc::new(OnceLock::new()),
            boss_reward_plan: Arc::default(),
            ground,
            target,
            activity_observed_at: observed_at,
            activity_at_death: None,
            damage_shares: Vec::new(),
            death_outfit_grant: None,
            boss_achievements: None,
            death_outfit: None,
            mummy_death: None,
            seasonal_boss: None,
            spider_death: None,
            world_change: None,
            world_encounter: None,
            prey_checkpoint: None,
            forge: None,
            corpse_bonus_loot: None,
            echo: None,
            callback_loot: Vec::new(),
            tutorial_loot: Arc::default(),
            source_callback_loot: None,
            task_board_recipients: Arc::default(),
            talisman: Arc::default(),
            boss_reward: None,
            activity_death: None,
            grizzly: None,
            objectives: None,
            source_death_pending: false,
            source_drop_rates: None,
            prepared_experience: Arc::default(),
            prepared_loot: Arc::default(),
            loot_words: Arc::default(),
            experience_route: Arc::default(),
            recorded_corpse: Arc::default(),
            boss_clock_settled: Arc::default(),
            boss_clock_only: false,
            source_completion: None,
            no_progression_logged: false,
        }
    }
}

/// Both source onDeath and the later physical drain use this same captured amount.
/// An uncertain XP commit must not resample Animus masteries on retry.
pub(super) async fn prepare_experience(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    entry: &mut PendingKillSettlement,
    rates: oteryn_gameplay_foundation::scheduled_events::EventRates,
) -> Result<Arc<CreatureRewardRow>, CharacterProgressionError> {
    let character = *entry.facts.principal.character.as_bytes();
    if entry.prepared_experience.get().is_none() {
        let principal = crate::domain::CharacterId::from_bytes(character)
            .map_err(|_| CharacterProgressionError::InvalidInput)?;
        let masteries = owner
            .root
            .read_animus_masteries(owner.character, principal)
            .await?;
        freeze_experience(entry, &masteries, rates)?;
    }
    let row = entry
        .row
        .as_mut()
        .ok_or(CharacterProgressionError::InvalidInput)?;
    let base = row.xp_amount.get();
    let prepared = entry
        .prepared_experience
        .get()
        .ok_or(CharacterProgressionError::InvalidInput)?;
    if prepared.creature != entry.creature
        || prepared.character != character
        || prepared.base != base
        || prepared.event_rate != rates.experience
    {
        return Err(CharacterProgressionError::InvalidInput);
    }
    Arc::make_mut(row).xp_amount = prepared.amount;
    entry.source_drop_rates.get_or_insert(rates);
    Ok(Arc::clone(row))
}

/// Freeze the experience of the death with the masteries that its principal has now.
fn freeze_experience(
    entry: &PendingKillSettlement,
    masteries: &[String],
    rates: oteryn_gameplay_foundation::scheduled_events::EventRates,
) -> Result<(), CharacterProgressionError> {
    let row = entry
        .row
        .as_ref()
        .ok_or(CharacterProgressionError::InvalidInput)?;
    let base = row.xp_amount.get();
    let mastered = masteries.iter().any(|key| key == &entry.creature);
    let animus =
        animus_mastery_experience(u64::try_from(base).unwrap_or(0), masteries.len(), mastered);
    let _ = entry.prepared_experience.set(PreparedKillExperience {
        creature: entry.creature.clone(),
        character: *entry.facts.principal.character.as_bytes(),
        base,
        event_rate: rates.experience,
        amount: oteryn_simulation_determinism::ExactI64::new(
            i64::try_from(animus).unwrap_or(i64::MAX),
        ),
    });
    Ok(())
}

/// Immutable classification and bounded recipient positions captured with the lethal event.
#[derive(Debug, Clone)]
pub(super) struct ForgeDeath {
    pub kind: crate::domain::forge_creature::ForgeCreature,
    pub origin: crate::foundation::MovementLocalPosition,
    pub recipients: Vec<(
        ExactActorRef,
        GameSessionId,
        crate::foundation::MovementLocalPosition,
    )>,
}

/// A principal identity: the captured session and its Character lease generation.
type Principal = (GameSessionId, u64);

type BossSpawnCycle = (String, u64, crate::content::BossPolicy);

struct QueuedKillHead {
    principal: Principal,
    death: CreatureDeathOccurrenceKey,
    boss_clock_only: bool,
}

impl PendingKillSettlement {
    fn pending_boss_clock(&self) -> Option<&BossSpawnCycle> {
        if self.boss_clock_settled.get().is_some() {
            return None;
        }
        self.ground.boss_spawn.as_ref()
    }
}

fn principal_of(entry: &PendingKillSettlement) -> Principal {
    (
        entry.facts.principal.session,
        entry.facts.principal.lease_generation,
    )
}

/// The phase of a `releasing` mark (§1.3 steps 2 and 4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReleasePhase {
    Sealed,
    Committing,
}

#[derive(Debug)]
struct ReleasingMark {
    /// This mark's identity: a mark cleared and created again for the principal is another
    /// mark, and a [`KillReleaseMark`] of the first one acts on nothing.
    id: u64,
    principal: Principal,
    phase: ReleasePhase,
    /// The hold slot of each release between its seal and its step 5. A grace expiry and a
    /// mismatch release of one lost epoch may hold it together; one ending retryable leaves it to
    /// the other. An unknown outcome gives up its hold and keeps the mark.
    holders: Vec<u64>,
    /// A holder's transaction ended the session.
    committed: bool,
    /// Entries appended for the marked principal, each with the phase at its park.
    parked: Vec<(PendingKillSettlement, ReleasePhase)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SourceDropRefusalReason {
    InvalidBossRewardPlan,
    QueueFull,
    PrincipalGone,
}

/// Only the original terminal disposition, never a reward entry beyond KILLRW-RL-01.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct RefusedSourceDrop {
    actor: ExactActorRef,
    death: CreatureDeathOccurrenceKey,
    reason: SourceDropRefusalReason,
}

#[derive(Debug, Default)]
struct KillQueueState {
    #[cfg(any(test, feature = "qualification-clock"))]
    qualification_echo_portal: QualificationEchoPortal,
    /// Hazard drops drawn at a death and not yet realized; bounded by `HAZARD_DROP_LIMIT`.
    hazard_drops: Vec<super::hazard::HazardDeathDrop>,
    /// What followed a death and is not shown yet; the monster turn takes them.
    death_followups: Vec<super::death_followups::DeathFollowup>,
    /// The next deaths' (pod, Patriarch) draws, replacing the decision root's.
    #[cfg(test)]
    forced_hazard_draws: Option<(u32, u32)>,
    /// Advisory deduplication follows the already bounded, exact corpse projections.
    analyser: Vec<(ExactActorRef, Arc<Mutex<super::analyser::DeathReceipts>>)>,
    boss_contributions: boss_reward_contribution::BossContributions,
    // Equipment-owner projections, independent of a held attack target or swing-cache epoch.
    proficiency_weapons: Vec<(ExactActorRef, GameSessionId, u64, Option<String>)>,
    proficiency_deaths: Vec<FrozenProficiencyDeath>,
    /// One frozen contribution per retained exact corpse projection; pruned on each death.
    prey_loot: Vec<(ExactActorRef, u8)>,
    /// At most one clock per bounded native corpse projection, including settled
    /// deaths whose original command may still replay. Pruned on every capture.
    death_clocks: Vec<(ExactActorRef, CapturedActivityDeath)>,
    /// Same retained-projection bound as death_clocks; no uncommitted death is
    /// recovered across a lost scope incarnation (D52).
    tutorial_loot: Vec<(
        ExactActorRef,
        Arc<OnceLock<crate::domain::loot_data::LootTableDefinition>>,
    )>,
    /// One terminal refusal per pending native death or retained corpse projection.
    /// Their existing carrier ceilings bound this metadata; no loot or principal is retained.
    source_refusals: Vec<RefusedSourceDrop>,
    queued: VecDeque<PendingKillSettlement>,
    /// Admission order survives retries and release parks. Bounded by KILLRW-RL-01.
    accepted_order: VecDeque<CreatureDeathOccurrenceKey>,
    /// Each in-flight entry's death, principal and killed actor.
    in_flight: Vec<(
        CreatureDeathOccurrenceKey,
        Principal,
        ExactActorRef,
        Vec<GameSessionId>,
    )>,
    reserved_loot_mints: usize,
    /// W22c: MINTs an in-flight settle reserved on top of its take (a Wealth Duplex roll).
    extra_loot_mints: Vec<(CreatureDeathOccurrenceKey, usize)>,
    releasing: Vec<ReleasingMark>,
    /// The last mark id or hold slot given out.
    last_id: u64,
}

impl KillQueueState {
    fn prune_source_refusals(&mut self, runtime: &ChannelRuntimeV1) {
        self.source_refusals.retain(|refused| {
            runtime.retains_corpse_projection(refused.actor)
                || runtime.source_creature_death_pending(refused.actor) == Ok(true)
        });
    }

    fn refuse_source_drop(
        &mut self,
        entry: &PendingKillSettlement,
        reason: SourceDropRefusalReason,
    ) {
        if (entry.source_death_pending || reason == SourceDropRefusalReason::InvalidBossRewardPlan)
            && !self
                .source_refusals
                .iter()
                .any(|refused| refused.actor == entry.target && refused.death == entry.facts.death)
        {
            self.source_refusals.push(RefusedSourceDrop {
                actor: entry.target,
                death: entry.facts.death,
                reason,
            });
        }
    }

    /// Release discards the Character's rewards but retains its exact boss death.
    fn end_principal_kills(
        &mut self,
        entries: impl IntoIterator<Item = PendingKillSettlement>,
    ) -> (bool, Vec<PendingKillSettlement>) {
        let mut pending_clock = false;
        let mut gone = Vec::new();
        for mut entry in entries {
            if entry.pending_boss_clock().is_some() {
                entry.boss_clock_only = true;
                self.queued.push_back(entry);
                pending_clock = true;
            } else {
                self.refuse_source_drop(&entry, SourceDropRefusalReason::PrincipalGone);
                gone.push(entry);
            }
        }
        (pending_clock, gone)
    }

    fn prune_accepted_order(&mut self) {
        let order = std::mem::take(&mut self.accepted_order);
        self.accepted_order = order
            .into_iter()
            .filter(|death| self.holds(*death))
            .collect();
    }

    fn holds(&self, death: CreatureDeathOccurrenceKey) -> bool {
        self.in_flight.iter().any(|(held, _, _, _)| *held == death)
            || self.queued.iter().any(|e| e.facts.death == death)
            || self
                .releasing
                .iter()
                .any(|mark| mark.parked.iter().any(|(e, _)| e.facts.death == death))
    }

    fn entries(&self) -> usize {
        self.queued.len()
            + self.in_flight.len()
            + self
                .releasing
                .iter()
                .map(|mark| mark.parked.len())
                .sum::<usize>()
    }

    fn mark(&mut self, principal: Principal) -> Option<&mut ReleasingMark> {
        self.releasing
            .iter_mut()
            .find(|mark| mark.principal == principal)
    }

    fn next_id(&mut self) -> u64 {
        self.last_id += 1;
        self.last_id
    }

    /// The mark `hold` was sealed under, if it still exists.
    fn held_mark(&mut self, hold: KillReleaseMark) -> Option<&mut ReleasingMark> {
        let mark = self
            .releasing
            .iter_mut()
            .find(|mark| mark.id == hold.mark && mark.principal == hold.principal);
        if mark.is_none() {
            stale_hold(hold);
        }
        mark
    }

    /// Remove mark `id` and give back its parked entries.
    fn unmark(&mut self, id: u64) -> Vec<PendingKillSettlement> {
        let Some(index) = self.releasing.iter().position(|mark| mark.id == id) else {
            return Vec::new();
        };
        let mark = self.releasing.swap_remove(index);
        mark.parked.into_iter().map(|(entry, _)| entry).collect()
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum AppendOutcome {
    Queued,
    /// The principal is `releasing`: the entry is parked under its mark in this phase.
    Parked(ReleasePhase),
    /// The death is already held or has its retained terminal source refusal: nothing changed.
    Duplicate,
    /// KILLRW-RL-01 is reached: the death settles nothing.
    Full,
}

pub enum TakeOutcome {
    Empty,
    /// The first entry's loot plan does not fit the in-flight MINT ceiling: it stays queued and
    /// the pass stops.
    CapacityWait,
    Taken(Box<TakenKillSettlement>),
}

/// The Channel's kill queue, stored behind the `attack` mutex.
#[derive(Debug, Default, Clone)]
pub struct KillSettlementQueue(
    Arc<KillQueueCore>,
    pub(super) Arc<Mutex<super::grizzly_kills::GrizzlyCaptureCache>>,
    Arc<super::public_kill_statistics::CaptureQueue>,
    pub(super) Arc<Mutex<super::quest_kill_objectives::ObjectiveCaptureCache>>,
);

#[derive(Debug, Default)]
struct KillQueueCore {
    state: Mutex<KillQueueState>,
    kill_notices: OnceLock<std::sync::Weak<super::raid_notices::ServerMessageHub>>,
}

#[cfg(any(test, feature = "qualification-clock"))]
#[derive(Debug, Default, PartialEq, Eq)]
enum QualificationEchoPortal {
    #[default]
    Disabled,
    Armed,
    Scheduled([u8; 16]),
}

#[derive(Debug, Clone)]
struct FrozenProficiencyContributor {
    actor: ExactActorRef,
    session: GameSessionId,
    last_damage_at_ms: u64,
    weapon: String,
}

#[derive(Debug, Clone)]
struct FrozenProficiencyDeath {
    target: ExactActorRef,
    occurrence: [u8; 16],
    contributors: Vec<FrozenProficiencyContributor>,
    reward_principal_gone: bool,
}

impl KillSettlementQueue {
    fn core(&self) -> &KillQueueCore {
        &self.0
    }

    #[cfg(any(test, feature = "qualification-clock"))]
    pub(super) fn enable_qualification_echo_portal(&self) {
        self.state().qualification_echo_portal = QualificationEchoPortal::Armed;
    }

    #[cfg(any(test, feature = "qualification-clock"))]
    pub(super) fn qualification_echo_raid(&self, occurrence: [u8; 16]) -> bool {
        self.state().qualification_echo_portal == QualificationEchoPortal::Scheduled(occurrence)
    }

    #[cfg(any(test, feature = "qualification-clock"))]
    pub(super) fn consume_qualification_echo_portal(&self) {
        self.state().qualification_echo_portal = QualificationEchoPortal::Disabled;
    }

    #[cfg(test)]
    pub(super) fn force_hazard_draws(&self, pod: u32, patriarch: u32) {
        self.state().forced_hazard_draws = Some((pod, patriarch));
    }

    fn push_hazard_drop(&self, drop: super::hazard::HazardDeathDrop) {
        const HAZARD_DROP_LIMIT: usize = 64;
        let mut state = self.state();
        if state.hazard_drops.len() < HAZARD_DROP_LIMIT {
            state.hazard_drops.push(drop);
        }
    }

    pub(super) fn take_hazard_drops(&self) -> Vec<super::hazard::HazardDeathDrop> {
        std::mem::take(&mut self.state().hazard_drops)
    }

    pub(super) fn take_death_followups(&self) -> Vec<super::death_followups::DeathFollowup> {
        std::mem::take(&mut self.state().death_followups)
    }

    pub(super) fn bind_kill_notices(&self, hub: &Arc<super::raid_notices::ServerMessageHub>) {
        self.core().kill_notices.get_or_init(|| Arc::downgrade(hub));
    }

    fn publish_boss_defeat(
        &self,
        runtime: &ChannelRuntimeV1,
        target: ExactActorRef,
        lethal: CapturedRewardPrincipal,
        creature: String,
    ) {
        let Some(hub) = self
            .core()
            .kill_notices
            .get()
            .and_then(std::sync::Weak::upgrade)
        else {
            return;
        };
        if !runtime
            .bound_attacker_lease(lethal.actor, lethal.session)
            .is_ok_and(|lease| {
                lease.character_id() == lethal.character
                    && lease.generation() == lethal.lease_generation
            })
        {
            return;
        }
        let receipts = self.analyser_receipts(runtime, target);
        if let Ok(mut receipts) = receipts.lock()
            && !receipts.boss_defeated
            && hub.send_current(
                lethal.session,
                oteryn_protocol_oteryn::zones_nologout::ServerMessage::BossDefeated(creature),
            )
        {
            receipts.boss_defeated = true;
        }
    }

    pub(super) fn statistics(&self) -> &super::public_kill_statistics::CaptureQueue {
        &self.2
    }

    /// Freeze the actual current native drop row at deferred task BEGIN,
    /// before any old row can reserve MINT capacity. Retries use the stored
    /// BEGIN rather than a later live type. Rowless source actors still own a
    /// deferred task independently of the ordinary reward queue.
    pub(super) fn freeze_source_drop_profile(
        &self,
        runtime: &ChannelRuntimeV1,
        begin: &oteryn_gameplay_entities::carrier::native_source_death::SourceCreatureDeathSeal,
        native: &crate::content::native_gameplay::NativeGameplayState,
    ) -> Result<(), ()> {
        if !begin.current_for(runtime) || native.source_digest() != begin.content_digest() {
            return Err(());
        }
        let creature = begin.definition_key().to_owned();
        let exclusion = runtime.world_loot_exclusion(&creature);
        let rewards = native.reward_table();
        let row = rewards.row(&creature).ok().map(|mut row| {
            exclude_world_loot(&mut row, exclusion);
            row
        });
        let progression = row
            .clone()
            .or_else(|| rewards.corpse_free_progression(&creature));
        let mut state = self.state();
        if state
            .in_flight
            .iter()
            .any(|(death, _, actor, _)| *death == begin.death_key() || *actor == begin.actor())
        {
            return Err(());
        }
        let matches = |entry: &PendingKillSettlement| {
            entry.target == begin.actor() && entry.facts.death == begin.death_key()
        };
        for entry in state
            .queued
            .iter()
            .chain(
                state
                    .releasing
                    .iter()
                    .flat_map(|mark| mark.parked.iter().map(|(entry, _)| entry)),
            )
            .filter(|entry| matches(entry))
        {
            if !entry.source_death_pending || (entry.boss_reward.is_some() && row.is_none()) {
                return Err(());
            }
        }
        let event_rates = oteryn_gameplay_foundation::scheduled_events::current_rates();
        let update = |entry: &mut PendingKillSettlement| {
            entry.source_drop_rates.get_or_insert(event_rates);
            // An unchanged native type already carries the ordinary frozen
            // reward composition (including the principal's Gut product
            // modifier). Refreshing that row from the base catalogue would
            // erase it merely because this species has a deferred source task.
            if entry.creature == creature {
                return;
            }
            entry.creature.clone_from(&creature);
            entry.row = progression.clone();
            entry.world_loot_exclusion = exclusion;
            if let (Some(boss), Some(reward)) = (&mut entry.boss_reward, &row) {
                boss.reward = Arc::clone(reward);
                // A later source form still has only the private reward route.
                // Keep its full table above; the physical corpse stays empty.
                if let Some(physical) = &mut entry.row {
                    Arc::make_mut(physical).loot_table.entries.clear();
                }
            }
        };
        for entry in state.queued.iter_mut().filter(|entry| matches(entry)) {
            update(entry);
        }
        for mark in &mut state.releasing {
            for (entry, _) in &mut mark.parked {
                if matches(entry) {
                    update(entry);
                }
            }
        }
        if let Some(row) = row {
            state
                .boss_contributions
                .replace_source_drop_reward(begin.actor(), row);
        }
        Ok(())
    }

    pub(super) fn retain_bakragore_source_loot(
        &self,
        runtime: &ChannelRuntimeV1,
        native: &crate::content::native_gameplay::NativeGameplayState,
        begin: &oteryn_gameplay_entities::carrier::native_source_death::SourceCreatureDeathSeal,
        source: &crate::durability::item_mint::BakragoreDeathLoot,
    ) -> Result<bool, ()> {
        if !source.matches_source(begin) || !source.current_for(runtime, native) {
            return Err(());
        }
        let item = source
            .source_item_id()
            .map(|id| {
                native
                    .reward_table()
                    .admitted_source_item(id)
                    .cloned()
                    .ok_or(())
            })
            .transpose()?;
        let matches = |entry: &PendingKillSettlement| {
            entry.target == begin.actor() && entry.facts.death == begin.death_key()
        };
        let mut state = self.state();
        if state
            .in_flight
            .iter()
            .any(|(death, _, actor, _)| *death == begin.death_key() || *actor == begin.actor())
        {
            return Err(());
        }
        let mut found = false;
        for entry in state
            .queued
            .iter()
            .chain(
                state
                    .releasing
                    .iter()
                    .flat_map(|mark| mark.parked.iter().map(|(entry, _)| entry)),
            )
            .filter(|entry| matches(entry))
        {
            if !entry.source_death_pending
                || entry.creature != DEATH_CREATURES.bakragore
                || entry
                    .source_callback_loot
                    .as_ref()
                    .is_some_and(|old| old != source)
            {
                return Err(());
            }
            found = true;
        }
        let reserve = |entry: &mut PendingKillSettlement| -> Result<(), ()> {
            if entry.source_callback_loot.is_none() && item.is_some() {
                entry.callback_loot.try_reserve(1).map_err(|_| ())?;
            }
            Ok(())
        };
        for entry in state.queued.iter_mut().filter(|entry| matches(entry)) {
            reserve(entry)?;
        }
        for mark in &mut state.releasing {
            for (entry, _) in &mut mark.parked {
                if matches(entry) {
                    reserve(entry)?;
                }
            }
        }
        let publish = |entry: &mut PendingKillSettlement| {
            if entry.source_callback_loot.is_none() {
                if let Some(item) = &item {
                    entry.callback_loot.push(item.clone());
                }
                entry.source_callback_loot = Some(source.clone());
            }
        };
        for entry in state.queued.iter_mut().filter(|entry| matches(entry)) {
            publish(entry);
        }
        for mark in &mut state.releasing {
            for (entry, _) in &mut mark.parked {
                if matches(entry) {
                    publish(entry);
                }
            }
        }
        Ok(found)
    }

    pub(super) fn has_source_drop(
        &self,
        begin: &oteryn_gameplay_entities::carrier::native_source_death::SourceCreatureDeathSeal,
    ) -> bool {
        let state = self.state();
        state
            .queued
            .iter()
            .chain(
                state
                    .releasing
                    .iter()
                    .flat_map(|mark| mark.parked.iter().map(|(entry, _)| entry)),
            )
            .any(|entry| entry.target == begin.actor() && entry.facts.death == begin.death_key())
    }

    /// Missing work alone proves nothing. A retained terminal refusal can finish a copied
    /// death without invoking an uncredited physical writer.
    pub(super) fn source_drop_refusal(
        &self,
        runtime: &ChannelRuntimeV1,
        begin: &oteryn_gameplay_entities::carrier::native_source_death::SourceCreatureDeathSeal,
    ) -> Result<Option<SourceDropRefusalReason>, ()> {
        if !begin.current_for(runtime) {
            return Err(());
        }
        let _ = runtime
            .source_creature_death_event_index(begin)
            .map_err(|_| ())?;
        let mut state = self.state();
        state.prune_source_refusals(runtime);
        let refused = state
            .source_refusals
            .iter()
            .find(|refused| refused.actor == begin.actor() && refused.death == begin.death_key());
        if refused.is_some() && state.holds(begin.death_key()) {
            return Err(());
        }
        Ok(refused.map(|refused| refused.reason))
    }

    /// Borrow the existing death's retained reward input without taking its corpse work.
    pub(super) fn source_death_experience(
        &self,
        runtime: &ChannelRuntimeV1,
        begin: &oteryn_gameplay_entities::carrier::native_source_death::SourceCreatureDeathSeal,
    ) -> Result<
        Option<(
            PendingKillSettlement,
            oteryn_gameplay_foundation::scheduled_events::EventRates,
        )>,
        (),
    > {
        if !begin.current_for(runtime) {
            return Err(());
        }
        let state = self.state();
        if state
            .in_flight
            .iter()
            .any(|(death, _, actor, _)| *death == begin.death_key() || *actor == begin.actor())
        {
            return Err(());
        }
        let mut entries = state
            .queued
            .iter()
            .chain(
                state
                    .releasing
                    .iter()
                    .flat_map(|mark| mark.parked.iter().map(|(entry, _)| entry)),
            )
            .filter(|entry| {
                entry.target == begin.actor() && entry.facts.death == begin.death_key()
            });
        let Some(entry) = entries.next() else {
            return Ok(None);
        };
        if entries.next().is_some()
            || !entry.source_death_pending
            || entry.creature != begin.definition_key()
        {
            return Err(());
        }
        Ok(Some((entry.clone(), entry.source_drop_rates.ok_or(())?)))
    }

    /// Release the pre-take barrier only after canonical source registration
    /// completed. Physical corpse persistence may subsequently yield/retry.
    pub(super) fn complete_source_drop(
        &self,
        runtime: &ChannelRuntimeV1,
        completed: &oteryn_gameplay_entities::carrier::native_source_death::SourceCreatureDeathCompletion,
    ) -> Result<(), ()> {
        if !completed.current_for(runtime) {
            return Err(());
        }
        let begin = completed.begin();
        let mut state = self.state();
        let matches = |entry: &PendingKillSettlement| {
            entry.target == begin.actor() && entry.facts.death == begin.death_key()
        };
        for entry in state.queued.iter_mut().filter(|entry| matches(entry)) {
            entry.source_completion = Some(completed.clone());
            entry.source_death_pending = false;
        }
        for mark in &mut state.releasing {
            for (entry, _) in &mut mark.parked {
                if matches(entry) {
                    entry.source_completion = Some(completed.clone());
                    entry.source_death_pending = false;
                }
            }
        }
        Ok(())
    }

    pub(super) fn analyser_receipts(
        &self,
        runtime: &ChannelRuntimeV1,
        target: ExactActorRef,
    ) -> Arc<Mutex<super::analyser::DeathReceipts>> {
        let mut state = self.state();
        state
            .analyser
            .retain(|(actor, _)| runtime.retains_corpse_projection(*actor));
        if let Some((_, receipts)) = state.analyser.iter().find(|(actor, _)| *actor == target) {
            return Arc::clone(receipts);
        }
        let receipts = Arc::default();
        state.analyser.push((target, Arc::clone(&receipts)));
        receipts
    }

    /// A parked or in-flight oldest death must settle before any later death can
    /// change a shared member's bounty and therefore the oldest death's bonus.
    fn ordered_head(&self) -> Result<Option<QueuedKillHead>, ()> {
        let mut state = self.state();
        state.prune_accepted_order();
        let Some(death) = state.accepted_order.front() else {
            return if state.entries() == 0 {
                Ok(None)
            } else {
                Err(())
            };
        };
        if !state.in_flight.is_empty() {
            return Err(());
        }
        state
            .queued
            .iter()
            .find(|entry| entry.facts.death == *death)
            .map(|entry| {
                Some(QueuedKillHead {
                    principal: principal_of(entry),
                    death: entry.facts.death,
                    boss_clock_only: entry.boss_clock_only,
                })
            })
            .ok_or(())
    }

    fn pending_boss_death(
        &self,
        death: CreatureDeathOccurrenceKey,
    ) -> Option<Box<PendingKillSettlement>> {
        self.state()
            .queued
            .iter()
            .find(|entry| entry.facts.death == death && entry.pending_boss_clock().is_some())
            .map(|entry| Box::new(entry.clone()))
    }

    fn finish_boss_clock_only(&self, death: CreatureDeathOccurrenceKey) {
        let mut state = self.state();
        if let Some(index) = state
            .queued
            .iter()
            .position(|entry| entry.facts.death == death)
            && let Some(entry) = state.queued.remove(index)
        {
            state.refuse_source_drop(&entry, SourceDropRefusalReason::PrincipalGone);
        }
    }

    #[cfg(test)]
    fn ordered_principal(&self) -> Result<Option<Principal>, ()> {
        self.ordered_head()
            .map(|head| head.map(|head| head.principal))
    }

    /// A sealed park predates the release commit point, so put it back before
    /// draining. A committing mark belongs to a release already sent and can only
    /// be reconciled; its later parks must never be settled for that release.
    fn prepare_ordered_release(&self, principal: Principal) -> bool {
        let mut state = self.state();
        let Some(mark) = state.mark(principal) else {
            return false;
        };
        if mark.phase == ReleasePhase::Committing {
            return true;
        }
        if !mark.parked.is_empty() {
            let id = mark.id;
            let parked = state.unmark(id);
            state.queued.extend(parked);
        }
        false
    }

    /// A Task Board command can affect a non-damaging shared member of any queued
    /// principal. Include parked and in-flight entries in the same KILLRW-RL-01 census.
    fn pending_principals(&self) -> Option<Vec<GameSessionId>> {
        let state = self.state();
        if state.entries() > KILLRW_RL_01_UNSETTLED_ENTRIES_PER_CHANNEL_MAX {
            return None;
        }
        let principals: std::collections::BTreeSet<_> = state
            .queued
            .iter()
            .map(|entry| entry.facts.principal.session)
            .chain(
                state
                    .in_flight
                    .iter()
                    .map(|(_, principal, _, _)| principal.0),
            )
            .chain(state.releasing.iter().flat_map(|mark| {
                mark.parked
                    .iter()
                    .map(|(entry, _)| entry.facts.principal.session)
            }))
            .collect();
        Some(principals.into_iter().collect())
    }

    fn has_pending(&self) -> bool {
        self.state().entries() != 0
    }

    /// The owner may retire only after queued deaths, executing settlements and
    /// retained actor-end release holds have all completed. Historical death
    /// memos do not represent pending work.
    pub(super) fn activity_retirement_drained(&self) -> bool {
        let state = self.state();
        state.queued.is_empty()
            && state.in_flight.is_empty()
            && state.releasing.is_empty()
            && state.reserved_loot_mints == 0
    }

    /// Actor-end saves drain deaths to which this session contributed, including another
    /// principal's queue. An in-flight settle must finish before the contributor can save.
    pub(super) fn proficiency_principals(&self, session: GameSessionId) -> Vec<GameSessionId> {
        let state = self.state();
        let mut principals: std::collections::BTreeSet<_> = state
            .queued
            .iter()
            .chain(
                state
                    .releasing
                    .iter()
                    .flat_map(|mark| mark.parked.iter().map(|(entry, _)| entry)),
            )
            .filter(|entry| {
                entry.facts.principal.session == session
                    || entry.boss_reward.as_ref().is_some_and(|reward| {
                        reward
                            .participants
                            .iter()
                            .any(|participant| participant.session == session)
                    })
                    || entry
                        .damage_shares
                        .iter()
                        .any(|share| share.session == Some(session))
            })
            .map(|entry| entry.facts.principal.session)
            .collect();
        for (_, principal, target, contributors) in &state.in_flight {
            if principal.0 == session
                || contributors.contains(&session)
                || state.boss_contributions.involves(*target, session)
                || state.proficiency_deaths.iter().any(|death| {
                    death.target == *target
                        && death
                            .contributors
                            .iter()
                            .any(|contributor| contributor.session == session)
                })
            {
                principals.insert(principal.0);
            }
        }
        principals.into_iter().collect()
    }

    pub(super) fn prune_proficiency(&self, runtime: &ChannelRuntimeV1) {
        let mut state = self.state();
        state.boss_contributions.prune(runtime);
        state.proficiency_weapons.retain(|(actor, session, _, _)| {
            runtime.player_control_facts(*actor, *session).is_ok()
        });
        state
            .proficiency_deaths
            .retain(|death| runtime.retains_corpse_projection(death.target));
    }
    pub(super) fn proficiency_equipment(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        revision: u64,
        weapon: Option<&str>,
    ) {
        let mut state = self.state();
        if state
            .proficiency_weapons
            .iter()
            .any(|(a, s, r, _)| *a == actor && *s == session && *r > revision)
        {
            return;
        }
        state
            .proficiency_weapons
            .retain(|(a, s, _, _)| *a != actor || *s != session);
        state
            .proficiency_weapons
            .push((actor, session, revision, weapon.map(str::to_owned)));
    }

    /// Read the existing equipment witness for an authenticated scope successor.
    /// Frozen death contributors remain owned by this queue and are not moved.
    pub(super) fn activity_proficiency_equipment(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Option<(u64, Option<String>)> {
        self.state()
            .proficiency_weapons
            .iter()
            .find(|(held, current, _, _)| *held == actor && *current == session)
            .map(|(_, _, revision, weapon)| (*revision, weapon.clone()))
    }

    fn freeze_proficiency(
        &self,
        runtime: &ChannelRuntimeV1,
        target: ExactActorRef,
        occurrence: [u8; 16],
        shares: &[crate::foundation::RewardDamageShare],
        reward_principal_gone: bool,
    ) {
        if !runtime
            .companion_snapshot_including_dead(target)
            .is_ok_and(|snapshot| {
                snapshot.state.master.is_none() && !snapshot.state.policy.is_familiar
            })
        {
            return;
        }
        let mut state = self.state();
        state.proficiency_weapons.retain(|(actor, session, _, _)| {
            runtime.player_control_facts(*actor, *session).is_ok()
        });
        state
            .proficiency_deaths
            .retain(|death| runtime.retains_corpse_projection(death.target));
        if state
            .proficiency_deaths
            .iter()
            .any(|death| death.occurrence == occurrence)
        {
            return;
        }
        let contributors = shares
            .iter()
            .filter_map(|share| {
                let session = share.session?;
                let lease = share.lease_generation?;
                let (actor, _, _, weapon) = state
                    .proficiency_weapons
                    .iter()
                    .find(|(_, s, _, _)| *s == session)?;
                let weapon = weapon.as_ref()?;
                let bound = runtime.bound_attacker_lease(*actor, session).ok()?;
                if bound.character_id() != share.character || bound.generation() != lease {
                    return None;
                }
                Some(FrozenProficiencyContributor {
                    actor: *actor,
                    session,
                    last_damage_at_ms: share.last_damage_at_ms?,
                    weapon: weapon.clone(),
                })
            })
            .collect();
        state.proficiency_deaths.push(FrozenProficiencyDeath {
            target,
            occurrence,
            contributors,
            reward_principal_gone,
        });
    }
    fn state(&self) -> MutexGuard<'_, KillQueueState> {
        self.core()
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(super) fn blocks_prey(&self, character: &[u8; 16]) -> bool {
        let state = self.state();
        let affects = |entry: &PendingKillSettlement| {
            entry.facts.principal.character.as_bytes() == character
                || entry
                    .damage_shares
                    .iter()
                    .any(|share| share.character.as_bytes() == character)
                || entry
                    .activity_at_death
                    .as_ref()
                    .is_none_or(|activity| activity.iter().any(|cell| cell.character == *character))
        };
        !state.in_flight.is_empty()
            || state.queued.iter().any(affects)
            || state
                .releasing
                .iter()
                .any(|mark| mark.parked.iter().any(|(entry, _)| affects(entry)))
    }

    fn prey_at_death(&self, runtime: &ChannelRuntimeV1, target: ExactActorRef, percent: u8) -> u8 {
        let mut state = self.state();
        // Retention is bounded by the carrier's existing pinned + unpinned corpse ceilings.
        // Once evicted, that exact death can no longer be projected or replayed by this runtime.
        state
            .prey_loot
            .retain(|(actor, _)| runtime.retains_corpse_projection(*actor));
        if let Some((_, frozen)) = state.prey_loot.iter().find(|(actor, _)| *actor == target) {
            return *frozen;
        }
        if !runtime.retains_corpse_projection(target) {
            return 0;
        }
        state.prey_loot.push((target, percent));
        percent
    }

    #[cfg(test)]
    pub(super) fn seed_herald_death_clock(&self, actor: ExactActorRef, deadline: i64) {
        self.state().death_clocks.push((
            actor,
            CapturedActivityDeath {
                creature: "oteryn:creature.herald_of_fire".into(),
                died_at_unix_ms: deadline,
                observed_at: None,
                protected_survivors: None,
            },
        ));
    }

    #[cfg(test)]
    pub(super) fn herald_death_times(&self, actor: ExactActorRef) -> Option<(i64, u64)> {
        let state = self.state();
        let room = state
            .death_clocks
            .iter()
            .find(|(boss, _)| *boss == actor)?
            .1
            .died_at_unix_ms;
        let entry = state.queued.iter().find(|entry| entry.target == actor)?;
        Some((room, entry.facts.died_at_unix_ms))
    }

    fn freeze_death_clock(
        &self,
        runtime: &ChannelRuntimeV1,
        target: ExactActorRef,
        creature: &str,
        observed_at: Option<oteryn_simulation_determinism::SemanticTimeMicros>,
    ) -> Option<CapturedActivityDeath> {
        let mut state = self.state();
        state
            .death_clocks
            .retain(|(actor, _)| runtime.retains_corpse_projection(*actor));
        if !runtime.retains_corpse_projection(target) {
            return None;
        }
        if let Some((_, frozen)) = state
            .death_clocks
            .iter()
            .find(|(actor, _)| *actor == target)
        {
            return (frozen.creature == creature).then(|| frozen.clone());
        }
        let died_at_unix_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .ok()
            .and_then(|at| i64::try_from(at.as_millis()).ok())?;
        let frozen = CapturedActivityDeath {
            creature: creature.to_owned(),
            died_at_unix_ms,
            observed_at,
            protected_survivors: runtime.protected_boss_outcome(target),
        };
        state.death_clocks.try_reserve(1).ok()?;
        state.death_clocks.push((target, frozen.clone()));
        Some(frozen)
    }

    fn freeze_tutorial_loot(
        &self,
        runtime: &ChannelRuntimeV1,
        target: ExactActorRef,
    ) -> Arc<OnceLock<crate::domain::loot_data::LootTableDefinition>> {
        let mut state = self.state();
        state
            .tutorial_loot
            .retain(|(actor, _)| runtime.retains_corpse_projection(*actor));
        if let Some((_, table)) = state
            .tutorial_loot
            .iter()
            .find(|(actor, _)| *actor == target)
        {
            return Arc::clone(table);
        }
        let table = Arc::default();
        if runtime.retains_corpse_projection(target) {
            state.tutorial_loot.push((target, Arc::clone(&table)));
        }
        table
    }

    pub(super) fn holds_death(&self, death: CreatureDeathOccurrenceKey) -> bool {
        self.state().holds(death)
    }

    pub fn append(&self, entry: PendingKillSettlement) -> AppendOutcome {
        let mut state = self.state();
        if state.holds(entry.facts.death)
            || state
                .source_refusals
                .iter()
                .any(|refused| refused.actor == entry.target && refused.death == entry.facts.death)
        {
            return AppendOutcome::Duplicate;
        }
        if state.entries() >= KILLRW_RL_01_UNSETTLED_ENTRIES_PER_CHANNEL_MAX {
            state.refuse_source_drop(&entry, SourceDropRefusalReason::QueueFull);
            return AppendOutcome::Full;
        }
        state.prune_accepted_order();
        state.accepted_order.push_back(entry.facts.death);
        if let Some(mark) = state.mark(principal_of(&entry)) {
            let phase = mark.phase;
            mark.parked.push((entry, phase));
            return AppendOutcome::Parked(phase);
        }
        state.queued.push_back(entry);
        AppendOutcome::Queued
    }

    /// §1.3 step 2, one critical section: when the queue holds no queued or in-flight entry of
    /// `principal`, mark it `releasing` (phase `sealed`) and give the caller a hold slot on the
    /// mark. A mark kept from an unknown outcome keeps its phase and parked entries.
    pub fn seal(&self, principal: Principal) -> Seal {
        let mut state = self.state();
        if state
            .in_flight
            .iter()
            .any(|(_, held, _, _)| *held == principal)
        {
            return Seal::InFlight;
        }
        if state.queued.iter().any(|e| principal_of(e) == principal) {
            return Seal::Queued;
        }
        let slot = state.next_id();
        let mark = if let Some(mark) = state.mark(principal) {
            mark.holders.push(slot);
            mark.id
        } else {
            let id = state.next_id();
            state.releasing.push(ReleasingMark {
                id,
                principal,
                phase: ReleasePhase::Sealed,
                holders: vec![slot],
                committed: false,
                parked: Vec::new(),
            });
            id
        };
        Seal::Sealed(KillReleaseMark {
            principal,
            mark,
            slot,
        })
    }

    /// §1.3 step 4, one critical section just before the transaction is sent: an entry parked
    /// in phase `sealed` aborts the release (the mark is cleared and the parked entries are
    /// queued, `false`); otherwise the mark moves to `committing` (`true`). No holder has sent
    /// its transaction while a `sealed` park exists, so an abort strands none of them. A hold
    /// whose mark another holder's abort cleared commits nothing, even under a newer mark of
    /// the principal.
    pub fn commit_point(&self, hold: KillReleaseMark) -> bool {
        let mut state = self.state();
        let Some(mark) = state
            .releasing
            .iter_mut()
            .find(|mark| mark.id == hold.mark && mark.holders.contains(&hold.slot))
        else {
            return false;
        };
        if mark
            .parked
            .iter()
            .all(|(_, phase)| *phase == ReleasePhase::Committing)
        {
            mark.phase = ReleasePhase::Committing;
            return true;
        }
        let parked = state.unmark(hold.mark);
        state.queued.extend(parked);
        false
    }

    /// §1.3 step 5, Committed: the session ended at the phase change, so parked Character
    /// rewards are refused. A pending boss clock returns to the Channel queue. The mark stays until
    /// [`KillSettlementQueue::forget_released`]. `held`: the caller gives up its hold.
    fn release_committed(&self, hold: KillReleaseMark, held: bool) {
        let parked = {
            let mut state = self.state();
            let parked = state
                .held_mark(hold)
                .map(|mark| {
                    if held {
                        give_back(mark, hold);
                    }
                    mark.committed = true;
                    std::mem::take(&mut mark.parked)
                })
                .unwrap_or_default();
            state
                .end_principal_kills(parked.into_iter().map(|(entry, _)| entry))
                .1
        };
        for entry in parked {
            refuse("principal_gone", &entry.creature);
        }
    }

    /// The released actor slot is removed: retire late Character rewards and retain boss clocks.
    fn forget_released(&self, hold: KillReleaseMark) {
        let parked = {
            let mut state = self.state();
            let parked = state.unmark(hold.mark);
            state.end_principal_kills(parked).1
        };
        for entry in parked {
            refuse("principal_gone", &entry.creature);
        }
    }

    /// §1.3 step 5, retryable failure: once no other release holds the mark and none ended the
    /// session, clear it and queue the parked entries for the resumed session. `held`: the
    /// caller gives up its hold.
    fn release_failed(&self, hold: KillReleaseMark, held: bool) {
        let mut state = self.state();
        let Some(mark) = state.held_mark(hold) else {
            return;
        };
        if held {
            give_back(mark, hold);
        }
        if mark.holders.is_empty() && !mark.committed {
            let parked = state.unmark(hold.mark);
            state.queued.extend(parked);
        }
    }

    /// §1.3 step 5, unknown outcome: give up the hold; the mark and its parked entries stay for
    /// the retry.
    fn release_unknown(&self, hold: KillReleaseMark) {
        if let Some(mark) = self.state().held_mark(hold) {
            give_back(mark, hold);
        }
    }

    /// The lost epoch was resumed, so no release of `session` committed: a mark that an unknown
    /// outcome left with no holder is cleared as retryable, and its parked entries are queued.
    pub fn release_orphaned(&self, session: GameSessionId) {
        let mut state = self.state();
        let orphaned: Vec<u64> = state
            .releasing
            .iter()
            .filter(|mark| {
                mark.principal.0 == session && mark.holders.is_empty() && !mark.committed
            })
            .map(|mark| mark.id)
            .collect();
        for id in orphaned {
            let parked = state.unmark(id);
            state.queued.extend(parked);
        }
    }

    /// Free `session`'s queued and parked entries whose principal has no live session: the
    /// session is over (`live == None`), or the entry's lease generation is not the live one.
    /// Their marks go with them. A pending boss clock survives loss of its loot recipient.
    pub fn discard_gone(&self, session: GameSessionId, live: Option<u64>) -> bool {
        let gone_principal = |(owner, lease): Principal| owner == session && Some(lease) != live;
        let (clock_pending, gone) = {
            let mut state = self.state();
            let (mut gone, kept) = std::mem::take(&mut state.queued)
                .into_iter()
                .partition::<Vec<_>, _>(|e| gone_principal(principal_of(e)));
            state.queued = kept.into();
            let (ended, marks) = std::mem::take(&mut state.releasing)
                .into_iter()
                .partition::<Vec<_>, _>(|mark| gone_principal(mark.principal));
            state.releasing = marks;
            gone.extend(
                ended
                    .into_iter()
                    .flat_map(|mark| mark.parked.into_iter().map(|(entry, _)| entry)),
            );
            state.end_principal_kills(gone)
        };
        for entry in gone {
            refuse("principal_gone", &entry.creature);
        }
        clock_pending
    }

    /// The killed actor of every queued, parked or in-flight entry: the corpse projections the
    /// queue still binds to (Codex 4248192466).
    pub(super) fn held_targets(&self) -> Vec<ExactActorRef> {
        let state = self.state();
        state
            .in_flight
            .iter()
            .map(|(_, _, target, _)| *target)
            .chain(state.queued.iter().map(|e| e.target))
            .chain(
                state
                    .releasing
                    .iter()
                    .flat_map(|mark| mark.parked.iter().map(|(e, _)| e.target)),
            )
            .collect()
    }

    pub(super) fn core_head(
        &self,
    ) -> Result<
        Option<(
            ExactActorRef,
            CreatureDeathOccurrenceKey,
            Option<oteryn_simulation_determinism::SemanticTimeMicros>,
        )>,
        (),
    > {
        let mut state = self.state();
        state.prune_accepted_order();
        let Some(death) = state.accepted_order.front() else {
            return if state.entries() == 0 {
                Ok(None)
            } else {
                Err(())
            };
        };
        let entry = state
            .queued
            .iter()
            .find(|entry| entry.facts.death == *death)
            .ok_or(())?;
        Ok(Some((
            entry.target,
            entry.facts.death,
            entry.activity_observed_at,
        )))
    }

    /// Read-only observation of the actual accepted core-death prefix.
    #[cfg(test)]
    pub(super) fn core_head_for_test(
        &self,
    ) -> Option<(
        ExactActorRef,
        CreatureDeathOccurrenceKey,
        Option<oteryn_simulation_determinism::SemanticTimeMicros>,
    )> {
        let state = self.state();
        let death = state.accepted_order.front()?;
        let entry = state
            .queued
            .iter()
            .find(|entry| entry.facts.death == *death)?;
        Some((entry.target, entry.facts.death, entry.activity_observed_at))
    }

    #[cfg(test)]
    pub fn has_session(&self, session: GameSessionId) -> bool {
        self.state()
            .queued
            .iter()
            .any(|e| e.facts.principal.session == session)
    }

    /// One critical section: the first entry of `session` at `lease_generation` reserves its
    /// planned loot MINTs and moves in flight. A plan error reserves nothing; the settle then
    /// reports it.
    #[cfg(test)]
    pub fn take(&self, session: GameSessionId, lease_generation: u64) -> TakeOutcome {
        self.take_inner(session, lease_generation, false, None)
    }

    #[cfg(test)]
    fn take_ordered(&self, session: GameSessionId, lease_generation: u64) -> TakeOutcome {
        self.take_inner(session, lease_generation, true, None)
    }

    fn take_inner(
        &self,
        session: GameSessionId,
        lease_generation: u64,
        ordered: bool,
        expected: Option<CreatureDeathOccurrenceKey>,
    ) -> TakeOutcome {
        let mut state = self.state();
        state.prune_accepted_order();
        if expected.is_some_and(|death| state.accepted_order.front() != Some(&death)) {
            return TakeOutcome::CapacityWait;
        }
        if ordered && !state.in_flight.is_empty() {
            return TakeOutcome::CapacityWait;
        }
        let Some(index) = state.queued.iter().position(|e| {
            e.facts.principal.session == session
                && e.facts.principal.lease_generation == lease_generation
                && (!ordered || state.accepted_order.front() == Some(&e.facts.death))
        }) else {
            return if ordered && state.entries() != 0 {
                TakeOutcome::CapacityWait
            } else {
                TakeOutcome::Empty
            };
        };
        let entry = &state.queued[index];
        if entry.boss_clock_only {
            return TakeOutcome::Empty;
        }
        // CPP's deferred death task freezes the current drop profile before
        // handlers complete. Never reserve MINTs or yield an immutable Taken
        // entry while that ordered source phase still owns this death.
        if entry.source_death_pending {
            return TakeOutcome::CapacityWait;
        }
        if entry.source_completion.as_ref().is_some_and(|completed| {
            completed.actor() != entry.target
                || completed.death_key() != entry.facts.death
                || completed.begin().definition_key() != entry.creature
        }) {
            return TakeOutcome::CapacityWait;
        }
        // One snapshot covers reservation and settlement, even across an event window edge.
        let event_rates = entry
            .source_drop_rates
            .unwrap_or_else(oteryn_gameplay_foundation::scheduled_events::current_rates);
        let loot_mints = entry.row.as_ref().map_or(0, |row| {
            if row.corpse_item.is_none() {
                return 0;
            }
            loot_table_mint_ceiling(
                entry.facts.death,
                &entry.creature,
                row,
                if entry.boss_reward.is_none() {
                    event_rates.loot
                } else {
                    100
                },
            )
            .and_then(|mints| {
                // Reserve the table's complete mint ceiling, rather than only this roll's
                // successful entries. Crystal applies its 95..105% factor while generating
                // loot (`data/libs/functions/monstertype.lua:89-100`), after this admission
                // point; capacity therefore has to cover every direct and nested candidate.
                mints
                    .checked_add(entry.callback_loot.len() + entry.corpse_bonus_mint_count())
                    .and_then(|mints| {
                        mints.checked_add(
                            usize::from(entry.creature == REWARDS.tutorial)
                                * REWARDS.tutorial_mints,
                        )
                    })
            })
            .unwrap_or(0)
        });
        // A plan that cannot fit even an idle scope must reach settle's terminal
        // capacity refusal, rather than wait forever for impossible headroom.
        let loot_mints = if check_inflight_loot_mint_capacity(0, loot_mints).is_ok() {
            loot_mints
        } else {
            0
        };
        let inflight_before = state.reserved_loot_mints;
        if check_inflight_loot_mint_capacity(inflight_before, loot_mints).is_err() {
            return TakeOutcome::CapacityWait;
        }
        let Some(mut entry) = state.queued.remove(index) else {
            return TakeOutcome::Empty;
        };
        // Ordinary deaths retain the same rate snapshot when an uncertain
        // settlement requeues their already prepared experience.
        entry.source_drop_rates.get_or_insert(event_rates);
        state.reserved_loot_mints = inflight_before + loot_mints;
        state.in_flight.push((
            entry.facts.death,
            principal_of(&entry),
            entry.target,
            entry.echo.as_ref().map_or_else(Vec::new, |echo| {
                echo.recipients
                    .iter()
                    .map(|recipient| recipient.session)
                    .collect()
            }),
        ));
        TakeOutcome::Taken(Box::new(TakenKillSettlement {
            queue: self.clone(),
            death: entry.facts.death,
            entry: Some(entry),
            loot_mints,
            inflight_before,
            event_rates,
        }))
    }
    /// W22c: reserve `extra` more loot MINTs for the in-flight `death`. `false` reserves
    /// nothing: the death is not in flight or the scope has no room for them now.
    pub fn reserve_extra_loot_mints(
        &self,
        death: CreatureDeathOccurrenceKey,
        extra: usize,
    ) -> bool {
        let mut state = self.state();
        if !state.in_flight.iter().any(|(held, _, _, _)| *held == death)
            || check_inflight_loot_mint_capacity(state.reserved_loot_mints, extra).is_err()
        {
            return false;
        }
        state.reserved_loot_mints += extra;
        state.extra_loot_mints.push((death, extra));
        true
    }

    /// Top up this death's existing take and extra reservations to its frozen
    /// exact plan, under the same scope counter lock used by take/release.
    fn ensure_loot_mint_reservation(
        &self,
        death: CreatureDeathOccurrenceKey,
        initial: usize,
        required: usize,
    ) -> bool {
        let mut state = self.state();
        if !state.in_flight.iter().any(|(held, _, _, _)| *held == death) {
            return false;
        }
        let held = initial
            + state
                .extra_loot_mints
                .iter()
                .filter(|(held, _)| *held == death)
                .map(|(_, extra)| *extra)
                .sum::<usize>();
        let extra = required.saturating_sub(held);
        if check_inflight_loot_mint_capacity(state.reserved_loot_mints, extra).is_err() {
            return false;
        }
        state.reserved_loot_mints += extra;
        if extra > 0 {
            state.extra_loot_mints.push((death, extra));
        }
        true
    }

    /// The number of releases holding `principal`'s mark.
    #[cfg(test)]
    pub fn holders(&self, principal: Principal) -> Option<usize> {
        self.state().mark(principal).map(|mark| mark.holders.len())
    }

    /// Every hold slot still counted on any mark.
    #[cfg(test)]
    pub fn hold_slots(&self) -> Vec<u64> {
        let state = self.state();
        let mut slots: Vec<u64> = state
            .releasing
            .iter()
            .flat_map(|mark| mark.holders.iter().copied())
            .collect();
        slots.sort_unstable();
        slots
    }

    /// The parked entries' phases under `principal`'s mark, and the mark's phase.
    #[cfg(test)]
    pub fn parked(&self, principal: Principal) -> Option<(ReleasePhase, Vec<ReleasePhase>)> {
        let mut state = self.state();
        state.mark(principal).map(|mark| {
            (
                mark.phase,
                mark.parked.iter().map(|(_, phase)| *phase).collect(),
            )
        })
    }

    #[cfg(test)]
    pub fn counts(&self) -> (usize, usize, usize) {
        let state = self.state();
        (
            state.queued.len(),
            state.in_flight.len(),
            state.reserved_loot_mints,
        )
    }
}

// SV09: Double Loot adds complete independent sets of ordinary loot, including nested drops.
// Crystal ff7ede59 data/libs/functions/monstertype.lua:4-10,123-124 gives each call its own
// uniqueness set. DailyBoosted already domain-separates rolls and their durable MINT ordinals.
fn apply_scheduled_loot_rate(
    table: &mut oteryn_gameplay_items::loot_plan::LootTableDefinition,
    rate: u32,
    creature: &str,
) {
    let backpack = orc_sam_backpack::take(creature, table);
    if rate >= 200 && rate.is_multiple_of(100) {
        let multiplier = u8::try_from(rate / 100).unwrap_or(u8::MAX);
        let (rolls, boosted_entries) = match table.algorithm {
            crate::combat::LootSelectionAlgorithm::DailyBoosted {
                extra_rolls,
                boosted_entries,
            } => (
                extra_rolls
                    .saturating_add(1)
                    .saturating_mul(multiplier)
                    .saturating_sub(1),
                boosted_entries,
            ),
            _ => (multiplier - 1, table.entries.len()),
        };
        table.algorithm = crate::combat::LootSelectionAlgorithm::DailyBoosted {
            extra_rolls: rolls,
            boosted_entries,
        };
        // Crystal functions.lua:68-71 raises the chance of the one base roll, Gut included; here
        // that is `multiplier - 1` more rolls of it. The rolls of a boost stay without Gut.
        keep_gut_on_base_rolls(&mut table.entries, multiplier - 1);
    } else {
        oteryn_gameplay_items::loot_plan::apply_configured_loot_rate(table, rate);
    }
    table.entries.extend(backpack);
}

fn keep_gut_on_base_rolls(entries: &mut [crate::combat::LootTableEntry], extra_rolls: u8) {
    for entry in entries {
        entry.details.gut_extra_rolls = extra_rolls;
        keep_gut_on_base_rolls(&mut entry.details.children, extra_rolls);
    }
}

fn loot_table_mint_ceiling(
    death: CreatureDeathOccurrenceKey,
    creature: &str,
    row: &CreatureRewardRow,
    event_loot_rate: u32,
) -> Option<usize> {
    fn guarantee(entries: &mut [oteryn_gameplay_items::loot_plan::LootTableEntry]) {
        for entry in entries {
            if entry
                .probability_ppm
                .is_some_and(|probability| probability > 0)
            {
                entry.probability_ppm = Some(1_000_000);
            }
            entry.details.gut_bonus_hundredths = 1_000;
            guarantee(&mut entry.details.children);
        }
    }

    let mut table = row.loot_table.clone();
    guarantee(&mut table.entries);
    if event_loot_rate >= 200 && event_loot_rate.is_multiple_of(100) {
        apply_scheduled_loot_rate(&mut table, event_loot_rate, creature);
    } else {
        let backpack = orc_sam_backpack::take(creature, &mut table);
        table.entries.extend(backpack);
    }
    let Some(reference) = &row.loot_table_ref else {
        return table.entries.is_empty().then_some(0);
    };
    plan_creature_loot(loot_plan_seed(death), reference, &table)
        .ok()
        .map(|plan| plan.entries.len())
}

/// An in-flight entry. Dropping it gives back its MINT reservation and requeues the entry at
/// the front unless [`TakenKillSettlement::finish`] consumed it.
pub struct TakenKillSettlement {
    queue: KillSettlementQueue,
    death: CreatureDeathOccurrenceKey,
    entry: Option<PendingKillSettlement>,
    loot_mints: usize,
    inflight_before: usize,
    event_rates: oteryn_gameplay_foundation::scheduled_events::EventRates,
}

impl TakenKillSettlement {
    pub fn entry(&self) -> Option<&PendingKillSettlement> {
        self.entry.as_ref()
    }

    pub const fn inflight_before(&self) -> usize {
        self.inflight_before
    }

    /// Reward settlement is final. Keep any outstanding boss clock in death order.
    pub fn finish(mut self) {
        if let Some(entry) = self.entry.as_mut()
            && entry.pending_boss_clock().is_some()
        {
            entry.boss_clock_only = true;
        } else {
            self.entry = None;
        }
    }

    /// The settle's outcome is unknown: the entry returns to the front of the queue.
    pub fn requeue(self) {}

    /// The creature key the first time the entry's missing progression binding is reported.
    fn mark_no_progression_logged(&mut self) -> Option<String> {
        let entry = self.entry.as_mut()?;
        (!std::mem::replace(&mut entry.no_progression_logged, true)).then(|| entry.creature.clone())
    }
}

impl Drop for TakenKillSettlement {
    fn drop(&mut self) {
        let mut state = self.queue.state();
        state.reserved_loot_mints = state.reserved_loot_mints.saturating_sub(self.loot_mints);
        let death = self.death;
        let extra: usize = state
            .extra_loot_mints
            .iter()
            .filter(|(held, _)| *held == death)
            .map(|(_, extra)| extra)
            .sum();
        state.extra_loot_mints.retain(|(held, _)| *held != death);
        state.reserved_loot_mints = state.reserved_loot_mints.saturating_sub(extra);
        state
            .in_flight
            .retain(|(death, _, _, _)| *death != self.death);
        if let Some(entry) = self.entry.take() {
            state.queued.push_front(entry);
        }
    }
}

/// Where a lethal arm appends: the Channel's queue and the active generation's reward rows.
#[derive(Clone, Copy)]
pub struct KillSink<'a> {
    pub prey: Option<&'a super::actor_spell::ChannelSpellStates>,
    pub activity: &'a [oteryn_gameplay_social_rules::shared_experience::SharedExperienceActivity],
    pub queue: &'a KillSettlementQueue,
    pub rewards: &'a CreatureRewardTable,
    /// The imported Charm catalogue the loot owner's Gut Charm resolves in (W22b).
    pub charms: Option<&'a crate::content::charm_source::CanonicalCharmCatalogue>,
}

/// Give back `hold`'s slot on its mark; a slot already given back is not counted again.
fn give_back(mark: &mut ReleasingMark, hold: KillReleaseMark) {
    if let Some(index) = mark.holders.iter().position(|slot| *slot == hold.slot) {
        mark.holders.swap_remove(index);
    } else {
        stale_hold(hold);
    }
}

/// A hold acted on a mark it no longer holds: the mark was cleared (an abort, a resumed epoch,
/// a gone principal) or the slot was given back. Nothing changes.
fn stale_hold(hold: KillReleaseMark) {
    debug_assert!(hold.mark != 0, "a hold always names a mark");
    operator_event(&format!(
        "kill_release_stale_hold mark={} slot={}",
        hold.mark, hold.slot
    ));
}

fn refuse(reason: &str, creature: &str) {
    operator_event(&format!(
        "kill_reward_refused reason={reason} creature={creature}"
    ));
}

fn exclude_world_loot(row: &mut Arc<CreatureRewardRow>, excluded: Option<&str>) {
    if let Some(item) = excluded {
        Arc::make_mut(row)
            .loot_table
            .entries
            .retain(|entry| entry.item.production_key != item);
    }
}

/// The real lethal callback freezes the same contributors, equipment and party
/// dependencies as ordinary XP. Only the source stack-40 non-summon is admitted.
///
/// Project `target`'s committed death and append its settle (§1.1–§1.3). `lethal` is the
/// attacker whose committed hit was lethal; it is the principal only when no contributor was
/// tracked. Runs under the runtime lock and never awaits.
pub fn record_creature_kill(
    runtime: &mut ChannelRuntimeV1,
    sink: KillSink<'_>,
    target: ExactActorRef,
    lethal: CapturedRewardPrincipal,
    now_ms: u64,
    observed_at: Option<oteryn_simulation_determinism::SemanticTimeMicros>,
) {
    if runtime.operator_spawn_id(target).is_some() {
        runtime.remove_dead_operator_creature(target);
        return;
    }
    record_quest_encounter_kill(runtime, sink, target, lethal, now_ms, observed_at, false);
}

fn record_quest_encounter_kill(
    runtime: &mut ChannelRuntimeV1,
    sink: KillSink<'_>,
    target: ExactActorRef,
    lethal: CapturedRewardPrincipal,
    now_ms: u64,
    observed_at: Option<oteryn_simulation_determinism::SemanticTimeMicros>,
    linked: bool,
) {
    let lethal_unix_micros = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|at| i64::try_from(at.as_micros()).ok());
    // Physical statistics precede every reward/principal/Bestiary admission.
    // The owner-issued lethal receipt proves death even for a no-corpse arena
    // or Instance; projections and rewards retain their existing independent rules.
    let snapshot = runtime.companion_snapshot_including_dead(target);
    let soulpit = runtime.soulpit_variant(target);
    let mut defeated = None;
    if let Ok(snapshot) = &snapshot {
        if snapshot.state.master.is_none()
            && !snapshot.state.policy.is_familiar
            && !soulpit.is_some_and(|tag| tag.is_summon)
        {
            let creature = &snapshot.state.policy.definition_key;
            let boss = snapshot.state.policy.reward_boss == Some(true)
                || sink.rewards.boss(creature).is_some()
                || soulpit.is_some_and(|tag| tag.boss.is_some());
            if let Ok(receipt) = runtime
                .borrow_combat_death()
                .committed_lethal_receipt(target)
                && let Ok(death) = receipt.statistics_death_key()
            {
                sink.queue.statistics().capture(
                    runtime,
                    target,
                    death,
                    creature,
                    boss,
                    super::npc_trade_command::unix_ms_now(),
                );
                if (boss
                    || runtime.is_raid_boss(target)
                    || runtime
                        .boss_spawns()
                        .iter()
                        .any(|spawn| spawn.actor == Some(target)))
                    && soulpit
                        .is_none_or(|tag| tag.stack == crate::domain::soulpit::SoulpitStack::Boss)
                {
                    defeated = Some(creature.clone());
                }
            }
        }
    } else {
        sink.queue
            .statistics()
            .source_gap(super::npc_trade_command::unix_ms_now());
    }
    if let Some(states) = sink.prey {
        super::quest_callbacks::maior::note_guardian_death(states, runtime, target, lethal);
        if let Some(observed) = observed_at {
            super::quest_callbacks::phosphorus::note_death(
                states,
                runtime,
                target,
                lethal,
                observed.get(),
            );
            super::quest_callbacks::timira::note_death(
                states,
                runtime,
                target,
                lethal,
                observed.get(),
            );
        }
        states
            .soul_war_callbacks
            .record_committed_death(runtime, target, now_ms);
        states.encounter_phases.note_death(
            runtime,
            target,
            observed_at.map_or(now_ms.saturating_mul(1000), |at| at.get()),
        );
    }
    if super::raid_live::continue_feroxa_death(runtime, target) {
        return;
    }
    let tibiadrome = runtime.is_tibiadrome(target);
    if tibiadrome || soulpit.is_some() {
        if (tibiadrome || defeated.is_some())
            && crate::combat::project_fixed_one_creature_death(
                &mut runtime.borrow_combat_death(),
                target,
            )
            .is_ok()
            && let Some(boss) = defeated
        {
            sink.queue
                .publish_boss_defeat(runtime, target, lethal, boss);
        }
        if !tibiadrome {
            // Soulpit owns its lifecycle and XP, separately from ordinary kill settlement.
            record_soulpit_kill(runtime, sink, target, lethal, now_ms, observed_at);
        }
        return;
    }
    let snapshot = runtime.companion_snapshot_including_dead(target);
    let wild = snapshot
        .as_ref()
        .is_ok_and(|view| view.state.master.is_none() && !view.state.policy.is_familiar);
    let personal_rewards = snapshot.as_ref().is_ok_and(|view| {
        view.state.master.is_none()
            && !view.state.policy.is_familiar
            && view.state.policy.reward_boss == Some(true)
    });
    let forge_kind = snapshot
        .as_ref()
        .ok()
        .filter(|s| s.state.master.is_none())
        .and_then(|s| s.forge.zip(s.state.policy.forge_difficulty));
    let creature = snapshot.map(|s| s.state.policy.definition_key.clone());
    let pin = runtime.content_pin();
    let hex = |bytes: [u8; 32]| bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
    let ground = DeathGroundContext {
        boss_spawn: runtime
            .boss_spawns()
            .iter()
            .find(|s| s.actor == Some(target))
            .map(|s| (s.key.clone(), s.cycle, s.policy)),
        map_revision: format!("sha256:{}", hex(pin.map_revision_digest())),
        content_revision: format!("sha256:{}", hex(pin.server_artifact_digest())),
        ruleset_revision: crate::interaction_chest_use::entry_chest::RULESET_REVISION.into(),
        sim_revision: crate::interaction_chest_use::entry_chest::SIM_REVISION.into(),
        native_room_placement_context: pin.frame_binding_digest().to_vec(),
    };
    let robbery = runtime
        .raid_identity_for_actor_including_dead(target)
        .ok()
        .flatten()
        .filter(|identity| {
            identity.wave == crate::durability::world_event::bank_robbery::RAID_WAVE
                && identity.entry == 0
        })
        .map(|identity| identity.firing_id);
    let daily_boost = runtime.daily_boost().cloned();
    // Freeze the principal's Prey boost on the death turn, before any command can reroll it.
    let first_projection = !runtime.retains_corpse_projection(target);
    if crate::combat::project_fixed_one_creature_death(&mut runtime.borrow_combat_death(), target)
        .is_err()
    {
        return;
    }
    if first_projection && let Some(states) = sink.prey {
        super::quest_callbacks::script_actors::note_death(states, runtime, target);
    }
    if let Some(boss) = defeated {
        sink.queue
            .publish_boss_defeat(runtime, target, lethal, boss);
    }
    if let Some(states) = sink.prey
        && let Some(peer) = states.encounter_phases.note_projected_death(
            runtime,
            target,
            observed_at.map_or(now_ms.saturating_mul(1000), |at| at.get()),
        )
    {
        record_quest_encounter_kill(runtime, sink, peer, lethal, now_ms, observed_at, true);
    }
    super::grizzly_kills::note_guardian_death(sink.queue, runtime, target);
    let Ok(creature) = creature else {
        refuse("no_loot_binding", "unknown");
        return;
    };
    if wild && let Some(states) = sink.prey {
        states.encounter_phases.shared_deaths.note_death(
            runtime,
            target,
            &creature,
            now_ms.saturating_mul(1000),
        );
    }
    if wild
        && first_projection
        && let Some(followup) = super::death_followups::after_death(runtime, target, &creature)
    {
        sink.queue.state().death_followups.push(followup);
    }
    if wild
        && first_projection
        && let Some(states) = sink.prey
    {
        states
            .quest_combat_gates
            .record(runtime, target, &creature, now_ms);
    }
    // Retain room victory independently of loot admission. If a personal reward
    // plan is admitted, its existing atomic settlement consumes the room death;
    // otherwise the nonreward descendant still needs this sealed occurrence.
    let in_instance = matches!(
        target.runtime_scope(),
        crate::foundation::RuntimeScopeRefV1::Instance { .. }
    );
    let overlord = oteryn_gameplay_quests::quest::source_deaths::overlord(&creature).is_some();
    let (activity_death, frozen_death_at, observed_at) = if in_instance || overlord {
        let Some(frozen) = sink
            .queue
            .freeze_death_clock(runtime, target, &creature, observed_at)
        else {
            refuse("death_clock_capture_unavailable", &creature);
            return;
        };
        let frozen_death_at = Some(frozen.died_at_unix_ms);
        // The XP receipt binds the original activity time to this exact death.
        let observed_at = if overlord {
            frozen.observed_at
        } else {
            observed_at
        };
        (in_instance.then_some(frozen), frozen_death_at, observed_at)
    } else {
        (None, None, observed_at)
    };
    let mut owner = runtime.borrow_combat_death();
    let Ok(top) = owner.top_damage_contributor(target) else {
        return;
    };
    if top.is_gone() {
        // The lethal session carries proficiency through the queue; XP keeps its refusal.
        refuse("principal_gone", &creature);
    }
    let (principal, last_damage_at_ms, untracked) = match top.present() {
        Some(winner) => (
            CapturedRewardPrincipal {
                character: winner.character,
                lease_generation: winner.lease_generation,
                session: winner.session,
                actor: winner.actor,
            },
            winner.last_damage_at_ms,
            false,
        ),
        None => (lethal, None, true),
    };
    // Runtime death mode gates copied callbacks independently. Admitted reward
    // bosses keep their private loot even when their deaths use the classic path.
    let full_reward = sink.rewards.row(&creature);
    let personal_reward_row = personal_rewards
        .then(|| full_reward.as_ref().ok().cloned())
        .flatten();
    // Crystal 201189f8 Creature::onDeath awards XP and monster credit before dropCorpse.
    let reward = full_reward.or_else(|reason| {
        sink.rewards
            .reward_boss_corpse(&creature)
            .or_else(|| sink.rewards.corpse_free_progression(&creature))
            .ok_or(reason)
    });
    let Ok(mut facts) =
        capture_projected_death_facts(&mut owner, target, principal, last_damage_at_ms, now_ms)
    else {
        return;
    };
    // Null-source linked damage does not turn the triggering player's hit into
    // damage credit for a boss they never attacked.
    if linked && untracked {
        let entry = PendingKillSettlement::without_materialization(
            facts,
            creature,
            None,
            ground,
            target,
            observed_at,
        );
        accept_encounter_kill(runtime, sink.queue, sink.prey, entry, lethal_unix_micros);
        return;
    }
    facts.bank_robbery = robbery;
    facts.died_at_unix_ms = u64::try_from(frozen_death_at.unwrap_or_else(|| {
        oteryn_gameplay_foundation::scheduled_events::current_unix_micros().div_euclid(1000)
    }))
    .unwrap_or(0);
    if untracked {
        // The lethal hit is the untracked principal's own clocked damage.
        facts.principal_last_damage_at_ms = Some(facts.death_at_ms);
    }
    let Ok(damage_shares) = owner.reward_damage_shares(target) else {
        refuse("damage_shares_unavailable", &creature);
        return;
    };
    // Crystal hazard_primal.lua:99-135 runs once per death, whatever the reward admission.
    #[cfg(test)]
    let forced_hazard_draws = sink.queue.state().forced_hazard_draws;
    #[cfg(not(test))]
    let forced_hazard_draws = None;
    if wild
        && first_projection
        && !personal_rewards
        && let Some(drop) = super::hazard::death_drop(
            runtime,
            target,
            facts.occurrence,
            &damage_shares
                .iter()
                .map(|share| *share.character.as_bytes())
                .collect(),
            forced_hazard_draws,
        )
    {
        sink.queue.push_hazard_drop(drop);
    }
    let death_outfit_grant = if wild {
        match DeathOutfitGrant::capture(runtime, target) {
            Ok(grant) => grant,
            Err(_) => {
                refuse("death_outfit_capture_unavailable", &creature);
                None
            }
        }
    } else {
        None
    };
    let boss_achievements = if wild {
        capture_boss_achievements(runtime, target, &creature)
    } else {
        None
    };
    if !top.is_gone()
        && let Some(states) = sink.prey
    {
        let receipts = sink.queue.analyser_receipts(runtime, target);
        if let Ok(mut receipts) = receipts.lock()
            && !receipts.kill
        {
            states.analyser.push(
                principal.actor,
                principal.session,
                oteryn_protocol_oteryn::analyser::AnalyserFact::Kill {
                    race: super::analyser::race(&creature),
                },
            );
            receipts.kill = true;
        }
    }
    let world_encounter = if wild && top.present().is_some() {
        crate::durability::world_event::changes::encounters::EncounterDeath::capture(
            runtime,
            target,
            &creature,
            principal.actor,
            principal.session,
        )
    } else {
        None
    };
    let mummy_death = if wild {
        use oteryn_gameplay_world_change::counter::ordered_use::mummy;
        let cohort = runtime.world_spawn_cohort(target);
        runtime.world_change_cycles().and_then(|(epoch, _)| {
            let (key, generation, home) = cohort?;
            if key != mummy::KEY || epoch.checked_add(1)? != generation {
                return None;
            }
            Some(
                crate::durability::world_event::changes::counters::ordered_use::MummyDeath {
                    epoch: *epoch,
                    at_ms: facts.died_at_unix_ms,
                    member: mummy::bindings()?.death((home.x, home.y, home.floor), &creature)?,
                },
            )
        })
    } else {
        None
    };
    let seasonal_boss = runtime
        .world_spawn_cohort(target)
        .and_then(|(cohort, year, _)| {
            let (key, phase) = cohort.split_once('@')?;
            let season = oteryn_gameplay_world_change::owner::seasonal::seasons()
                .iter()
                .find(|season| season.key == key)?;
            let at_ms = i64::try_from(facts.died_at_unix_ms).ok()?;
            let participants = damage_shares
                .iter()
                .filter(|share| {
                    share.total > 0
                        && share.last_damage_at_ms.is_some_and(|at| {
                            at <= facts.death_at_ms
                                && facts.death_at_ms - at <= season.recent_damage_ms
                        })
                })
                .map(|share| share.character)
                .collect();
            Some(
                crate::durability::world_event::changes::seasonal::BossDeath {
                    season,
                    cohort_year: year,
                    phase: phase.parse().ok()?,
                    boss: creature.clone(),
                    at_ms,
                    participants,
                },
            )
        });
    let spider_death =
        if wild && creature == crate::durability::world_event::changes::variants::SPIDER_BOSS {
            runtime
                .world_change_cycles()
                .map(|(epoch, _)| *epoch)
                .and_then(|epoch| {
                    crate::durability::world_event::changes::variants::SpiderDeath::capture(
                        runtime,
                        target,
                        principal.character,
                        epoch,
                    )
                })
        } else {
            None
        };
    let world_change = if wild {
        runtime.world_change_cycles().and_then(|(epoch, cycles)| {
            let mut credits = world_change_credits(&creature, facts.corpse);
            let cohort = runtime.world_spawn_cohort(target);
            use crate::durability::world_event::changes::counters::{
                self, COUNTER_COUNT, CounterKind, Credit,
            };
            if let Some((key, _, home)) = cohort {
                credits.extend(counters::bindings().ok().and_then(|bindings| {
                    bindings.cohort_credit(key, &creature, (home.x, home.y, home.floor))
                }));
                if let Some(wave) = key
                    .strip_prefix(&COHORTS.wave_prefix)
                    .and_then(|wave| wave.parse::<u8>().ok())
                    && let Some(ordinal) =
                        oteryn_gameplay_world::terrain_tools::voice_servant_ordinal((
                            home.x, home.y, home.floor,
                        ))
                    && (COHORTS.waves[0]..=COHORTS.waves[1]).contains(&wave)
                {
                    credits.push((
                        CounterKind::TheirMastersVoice,
                        Credit::VoiceServant { wave, ordinal },
                    ));
                } else if let Some(ordinal) =
                    oteryn_gameplay_world_change::phase::home_credit(key, &creature)
                {
                    credits.push((CounterKind::Thornfire, Credit::Kill(ordinal)));
                } else if key == COHORTS.mage {
                    credits.push((CounterKind::TheirMastersVoice, Credit::VoiceMage));
                }
            }
            if credits.is_empty() {
                return None;
            }
            let mut generations = [0; COUNTER_COUNT];
            for kind in crate::durability::world_event::changes::counters::CounterKind::ALL {
                generations[kind.index()] = match cycles.get(kind.key()) {
                    Some(generation) => *generation,
                    None if kind == CounterKind::Thornfire => 0,
                    None => return None,
                };
            }
            if let Some((key, generation, _)) = cohort {
                let kind = if key.starts_with(&COHORTS.voice_prefix) {
                    Some(CounterKind::TheirMastersVoice)
                } else if key.starts_with(&COHORTS.thornfire_prefix) {
                    Some(CounterKind::Thornfire)
                } else {
                    CounterKind::from_key(key)
                };
                if let Some(kind) = kind {
                    generations[kind.index()] = generation;
                }
            }
            Some((
                *epoch,
                crate::durability::world_event::changes::counters::CreditEvent {
                    source_kind: 1,
                    occurrence: crate::durability::party_kill_xp::encode_death_key(facts.death),
                    credits,
                    counter_generations: generations,
                    occurred_at_ms: facts.died_at_unix_ms,
                    character: Some(principal.character),
                },
            ))
        })
    } else {
        None
    };
    let source = sink.rewards.encounter_facts(&creature);
    let prey_checkpoint = sink.prey.and_then(|states| {
        states.prey_kill_checkpoint(
            runtime,
            principal.actor,
            principal.session,
            &creature,
            observed_at.map_or(now_ms.saturating_mul(1000), |at| at.get()),
        )
    });
    let portal_draw = || {
        super::echo_warden::draw(
            runtime,
            facts.occurrence,
            "ECHO_WARDEN_PORTAL",
            REWARDS.portal_roll[0],
            REWARDS.portal_roll[1],
        )
    };
    #[cfg(any(test, feature = "qualification-clock"))]
    let forced = sink.queue.state().qualification_echo_portal == QualificationEchoPortal::Armed;
    #[cfg(not(any(test, feature = "qualification-clock")))]
    let forced = false;
    let echo_effect = (if forced { Some(1) } else { portal_draw() }).and_then(|draw| {
        runtime
            .record_echo_death(
                oteryn_gameplay_entities::carrier::echo_warden::EchoDeathInput {
                    death: facts.death,
                    occurrence: facts.occurrence,
                    bestiary_stars: source.and_then(|source| source.bestiary_stars),
                    has_boss_race: source.is_some_and(|source| source.has_boss_race),
                    draw,
                    now_ms,
                },
            )
            .ok()
    });
    #[cfg(any(test, feature = "qualification-clock"))]
    if forced && echo_effect == Some(crate::domain::echo_warden::EchoDeathEffect::SchedulePortal) {
        sink.queue.state().qualification_echo_portal =
            QualificationEchoPortal::Scheduled(facts.occurrence);
    }
    let echo = (echo_effect
        == Some(crate::domain::echo_warden::EchoDeathEffect::FirstSpeciesReward))
    .then(|| {
        super::echo_warden::rewards::capture_recipients(
            runtime,
            source
                .and_then(|source| source.bestiary_stars)
                .unwrap_or(u8::MAX),
            &damage_shares,
        )
    });
    facts.boosted_boss = daily_boost
        .as_ref()
        .is_some_and(|choice| choice.boss == creature);
    let mut row = match reward {
        Ok(row) => row,
        Err(reason) => {
            // Ordinary reward admission remains closed. A recognised native quest
            // death with a present principal may carry its separately sourced work;
            // no fallback invents XP, a loot table, corpse Item or Bestiary race.
            let boss = sink.rewards.boss(&creature);
            if death_outfit_key(&creature).is_none()
                && !overlord
                && death_outfit_grant.is_none()
                && boss_achievements.is_none()
                && boss.is_none()
                && (top.present().is_none()
                    || !super::grizzly_kills::tracks_creature(&creature)
                        && !super::grizzly_kills::tracks_native_creature(sink.queue, &creature)
                        && !tracks_native_progression(&creature)
                        && !sink.prey.is_some_and(|states| {
                            states.encounter_phases.has_terminal(runtime, target)
                        })
                        && !oteryn_gameplay_quests::quest::source_deaths::tracks_creature(
                            &creature,
                        ))
            {
                refuse(reason.as_str(), &creature);
                // Echo's first-species callback precedes ordinary loot admission in the
                // donor. Missing a native corpse row must not lose these points.
                // A missing native corpse cannot erase the independently frozen
                // Prey kill counter. Its actual settled loot value remains zero.
                if echo.is_some()
                    || prey_checkpoint.is_some()
                    || spider_death.is_some()
                    || world_change.is_some()
                    || ground.boss_spawn.is_some()
                    || world_encounter.is_some()
                    || seasonal_boss.is_some()
                    || mummy_death.is_some()
                {
                    accept_encounter_kill(
                        runtime,
                        sink.queue,
                        sink.prey,
                        PendingKillSettlement {
                            facts,
                            creature,
                            row: None,
                            world_loot_exclusion: None,
                            soulpit_experience: None,
                            encounter_experience: None,
                            bosstiary_only: None,
                            boss_slot_bonuses: Arc::new(OnceLock::new()),
                            boss_pity: Arc::new(OnceLock::new()),
                            boss_reward_plan: Arc::default(),
                            ground,
                            target,
                            activity_observed_at: observed_at,
                            activity_at_death: None,
                            damage_shares,
                            death_outfit_grant: None,
                            boss_achievements: None,
                            death_outfit: None,
                            mummy_death,
                            seasonal_boss,
                            spider_death,
                            world_change,
                            world_encounter,
                            prey_checkpoint,
                            forge: None,
                            corpse_bonus_loot: None,
                            echo,
                            callback_loot: Vec::new(),
                            tutorial_loot: Arc::default(),
                            source_callback_loot: None,
                            task_board_recipients: Arc::default(),
                            talisman: Arc::default(),
                            boss_reward: None,
                            activity_death: None,
                            grizzly: None,
                            objectives: None,
                            source_death_pending: false,
                            source_drop_rates: None,
                            prepared_experience: Arc::default(),
                            prepared_loot: Arc::default(),
                            loot_words: Arc::default(),
                            experience_route: Arc::default(),
                            recorded_corpse: Arc::default(),
                            boss_clock_settled: Arc::default(),
                            boss_clock_only: false,
                            source_completion: None,
                            no_progression_logged: false,
                        },
                        lethal_unix_micros,
                    );
                }
                return;
            }
            let entry = if let Some(boss) = boss {
                PendingKillSettlement::for_bosstiary(
                    facts,
                    boss.clone(),
                    ground,
                    target,
                    observed_at,
                )
            } else {
                PendingKillSettlement::without_materialization(
                    facts,
                    creature.clone(),
                    None,
                    ground,
                    target,
                    observed_at,
                )
            };
            let mut entry = entry;
            // Keep source-qualified quest XP independent of ordinary corpse/loot
            // admission. The same native death, bounded frozen census and atomic
            // party XP writer own its eventual progression; no synthetic reward row.
            let personal_objective =
                oteryn_gameplay_quests::quest::native_kill_goals::load().is_ok_and(|goals| {
                    goals.iter().any(|goal| {
                        goal.origins
                            .iter()
                            .any(|origin| origin.creature == creature)
                    })
                }) || oteryn_gameplay_quests::quest::kill_objectives::OBJECTIVES
                    .iter()
                    .any(|objective| objective.creature == creature);
            if top.present().is_some()
                && (tracks_native_progression(&creature) || personal_objective)
            {
                let amount = if tracks_native_progression(&creature) {
                    let Some(amount) = source
                        .and_then(|facts| facts.experience)
                        .and_then(|amount| i64::try_from(amount).ok())
                    else {
                        refuse("encounter_experience_unavailable", &creature);
                        return;
                    };
                    amount
                } else {
                    // Personal objectives still need the exact native death audit
                    // when the corpse is unqualified. This grants no ordinary XP.
                    0
                };
                let amount = if daily_boost
                    .as_ref()
                    .is_some_and(|choice| choice.creature == creature)
                {
                    let Some(amount) = amount.checked_mul(2) else {
                        return;
                    };
                    amount
                } else {
                    amount
                };
                let Ok(activity) = super::party_xp::capture_activity_at_death(
                    runtime,
                    principal.character,
                    &damage_shares,
                    sink.activity,
                ) else {
                    refuse("activity_census_unavailable", &creature);
                    return;
                };
                entry.encounter_experience =
                    Some(oteryn_simulation_determinism::ExactI64::new(amount));
                entry.activity_at_death = activity;
            }
            // Crystal creaturescripts_magma_bubble_death.lua:12-23 and M24 kill
            // steps use actual damaging players independently of corpse MINT
            // qualification. Preserve the native lethal ledger on the rowless path.
            entry.damage_shares = damage_shares;
            entry.death_outfit_grant = death_outfit_grant;
            entry.boss_achievements = boss_achievements;
            // Only the actual lethal producer supplies the retained Instance clock.
            entry.activity_death = activity_death;
            entry.spider_death = spider_death;
            entry.world_change = world_change;
            entry.mummy_death = mummy_death;
            entry.seasonal_boss = seasonal_boss;
            refuse(reason.as_str(), &creature);
            entry.prey_checkpoint = prey_checkpoint;
            accept_encounter_kill(runtime, sink.queue, sink.prey, entry, lethal_unix_micros);
            return;
        }
    };
    let world_loot_exclusion = runtime.world_loot_exclusion(&creature);
    exclude_world_loot(&mut row, world_loot_exclusion);
    let mut loot_reasons = loot_notice::LootReasons::default();
    if let Some(choice) = daily_boost {
        let boosted_creature = creature == choice.creature;
        let boosted_boss = creature == choice.boss;
        if boosted_creature {
            let Ok(base) = u64::try_from(row.xp_amount.get()) else {
                return;
            };
            let Ok(amount) = crate::content::daily_boost::apply_daily_boost(
                base,
                &creature,
                &choice.creature,
                (2, 1),
            )
            .and_then(|v| {
                i64::try_from(v).map_err(|_| crate::content::daily_boost::DailyBoostError::Overflow)
            }) else {
                refuse("daily_boost_xp_overflow", &creature);
                return;
            };
            Arc::make_mut(&mut row).xp_amount =
                oteryn_simulation_determinism::ExactI64::new(amount);
        }
        if boosted_creature || boosted_boss {
            let row = Arc::make_mut(&mut row);
            if row.loot_table.algorithm
                == crate::combat::LootSelectionAlgorithm::IndependentBernoulliPpm
            {
                // Canary's default boss bonus is +250%: two additional rolls and a
                // deterministic third using the Reference inclusive 0..=100 draw.
                let extra_rolls = if boosted_boss {
                    use sha2::{Digest, Sha256};
                    let mut hash = Sha256::new();
                    hash.update(b"oteryn:daily-boost:boss-roll:v1");
                    hash.update(facts.occurrence);
                    let digest = hash.finalize();
                    let draw = u64::from_be_bytes([
                        digest[0], digest[1], digest[2], digest[3], digest[4], digest[5],
                        digest[6], digest[7],
                    ]);
                    2 + u8::from(draw % 101 < 50)
                } else {
                    1
                };
                let boosted_entries = if boosted_boss {
                    // Boss bonus rerolls equipment only, never gold, creature products, other
                    // consumables or a unique entry (W13). Stable partition keeps replay
                    // ordinals deterministic.
                    oteryn_gameplay_items::loot_plan::partition_daily_boss_bonus_entries(
                        &mut row.loot_table.entries,
                        |key| sink.rewards.is_daily_boss_equipment(key),
                    )
                } else {
                    row.loot_table.entries.len()
                };
                row.loot_table.algorithm = crate::combat::LootSelectionAlgorithm::DailyBoosted {
                    extra_rolls,
                    boosted_entries,
                };
                loot_reasons.boosted = boosted_creature;
            }
        }
    }
    let fiendish_sliver = if !top.is_gone()
        && personal_reward_row.is_none()
        && row.corpse_item.is_some()
        && matches!(
            forge_kind,
            Some((crate::domain::forge_creature::ForgeCreature::Fiendish, _))
        ) {
        let Some(sliver) = sink.rewards.forge_sliver() else {
            refuse("forge_sliver_inadmissible", &creature);
            return;
        };
        let count = u32::from(crate::domain::forge_creature::slivers(facts.occurrence[14]));
        Some(crate::combat::LootTableEntry {
            min_count: count,
            max_count: count,
            ..sliver.clone()
        })
    } else {
        None
    };
    if let Some((kind, _)) = forge_kind {
        let amount = if oteryn_gameplay_foundation::scheduled_events::current_rates()
            .overload_profile
            .is_some()
        {
            kind.overload_experience(row.xp_amount.get())
        } else {
            kind.experience(row.xp_amount.get())
        };
        let Some(amount) = amount else {
            refuse("forge_xp_overflow", &creature);
            return;
        };
        Arc::make_mut(&mut row).xp_amount = oteryn_simulation_determinism::ExactI64::new(amount);
    }
    sink.queue.freeze_proficiency(
        runtime,
        target,
        facts.occurrence,
        &damage_shares,
        top.is_gone(),
    );
    // The hazard and Prey rolls below come after these entries.
    let base_entries = row.loot_table.entries.len();
    if let Some(effects) =
        super::hazard::effects(runtime, principal.actor, principal.session, target)
    {
        let Ok(base) = u64::try_from(row.xp_amount.get()) else {
            return;
        };
        let Ok(amount) = effects.experience(base).and_then(|value| {
            i64::try_from(value).map_err(|_| {
                oteryn_gameplay_encounters::bosses::hazard_primal::HazardError::Overflow
            })
        }) else {
            return;
        };
        Arc::make_mut(&mut row).xp_amount = oteryn_simulation_determinism::ExactI64::new(amount);
        let entropy = u64::from_be_bytes(facts.occurrence[..8].try_into().unwrap_or_default());
        let draw = crate::domain::uniform_draw::uniform_draw(entropy, 0, 100) as u32;
        let extra_rolls = effects.extra_loot_rolls(draw);
        // `ondroploot_hazard.lua:33-37`: with `partyShareLootBoosts = false` only one roll is named.
        loot_reasons.hazard = extra_rolls == 1;
        for _ in 0..extra_rolls {
            let extra: Vec<_> =
                orc_sam_backpack::ordinary_entries(&creature, &row.loot_table.entries)
                    .cloned()
                    .collect();
            Arc::make_mut(&mut row).loot_table.entries.extend(extra);
        }
    }
    let percent = sink.prey.map_or(0, |states| {
        states.prey_percent(
            runtime,
            principal.actor,
            principal.session,
            &creature,
            4,
            now_ms * 1000,
        )
    });
    let percent = sink.queue.prey_at_death(runtime, target, percent);
    // One independent trigger plus two <=7-entry rolls stay within PREY-0 R4's 29 draws.
    let base = sink
        .rewards
        .row(&creature)
        .ok()
        .filter(|base| base.loot_table.entries.len() <= 7);
    if percent > 0
        && let Some(base) = base
    {
        use sha2::Digest as _;
        let roll = sha2::Sha256::digest(
            [
                b"oteryn.prey.loot.v1".as_slice(),
                facts.occurrence.as_slice(),
            ]
            .concat(),
        );
        let value = u64::from_be_bytes(roll[..8].try_into().unwrap_or([0; 8]));
        let draw = ((u128::from(value) * 100) >> 64) as u8;
        if draw < percent {
            loot_reasons.prey = true;
            Arc::make_mut(&mut row).loot_table.entries.extend(
                orc_sam_backpack::ordinary_entries(&creature, &base.loot_table.entries).cloned(),
            );
        }
    }
    let activity_at_death = match super::party_xp::capture_activity_at_death(
        runtime,
        principal.character,
        &damage_shares,
        sink.activity,
    ) {
        Ok(cells) => cells,
        Err(_) => {
            refuse("activity_census_unavailable", &creature);
            return;
        }
    };
    let forge = forge_kind.and_then(|(kind, _difficulty)| {
        let origin = runtime.read_actor_position(target).ok()?.position();
        let census = runtime.positioned_player_census().ok()?;
        let mut involved = std::collections::BTreeSet::new();
        involved.insert(*principal.character.as_bytes());
        involved.extend(damage_shares.iter().map(|d| *d.character.as_bytes()));
        for (actor, _, session) in &census {
            if runtime
                .bound_attacker_lease(*actor, *session)
                .is_ok_and(|lease| involved.contains(lease.character_id().as_bytes()))
                && let Ok(Some(party)) = runtime.cached_world_party(*actor, *session)
                && party.is_well_formed()
            {
                involved.extend(party.members.iter().map(|m| m.character));
            }
        }
        let recipients: Vec<_> = census
            .into_iter()
            .filter_map(|(actor, at, session)| {
                let lease = runtime.bound_attacker_lease(actor, session).ok()?;
                involved
                    .contains(lease.character_id().as_bytes())
                    .then_some((actor, session, at.position()))
            })
            .take(51)
            .collect();
        if recipients.len() > 50 {
            return None;
        }
        Some(ForgeDeath {
            kind,
            origin,
            recipients,
        })
    });
    // W22b: the loot owner's Gut Charm on this race widens the creature products of the base
    // roll. Crystal `ondroploot__base.lua:18-21` alone passes it; the Prey, hazard, boost and
    // Wealth Duplex rolls have `gut = false`.
    let gut = sink.prey.zip(sink.charms).map_or(0, |(states, charms)| {
        super::attack::charm_combat::gut_bonus_hundredths(
            states,
            runtime,
            charms,
            principal.actor,
            principal.session,
            &creature,
            &oteryn_simulation_determinism::GameplayDecisionRoot::from_bytes(
                runtime.content_pin().server_artifact_digest(),
            ),
            oteryn_simulation_determinism::DecisionOccurrenceId::from_bytes(facts.occurrence),
        )
    });
    if gut > 0 {
        apply_gut_to_base_roll(&mut Arc::make_mut(&mut row).loot_table, base_entries, gut);
    }
    if top.is_gone() {
        // A proficiency-only entry reserves no loot MINT capacity.
        Arc::make_mut(&mut row).loot_table.entries.clear();
    }
    let mut callback_loot = Vec::new();
    let mut corpse_gems = Vec::new();
    if row.corpse_item.is_some() && !top.is_gone() {
        if echo.is_some() {
            if let Some(scroll) =
                super::echo_warden::drops::warden_scroll(runtime, sink.rewards, facts.occurrence)
            {
                callback_loot.push(scroll);
            } else {
                refuse("echo_warden_scroll_inadmissible", &creature);
            }
            if let Some(catalyst) =
                super::echo_warden::drops::warden_catalyst(runtime, sink.rewards, facts.occurrence)
            {
                callback_loot.push(catalyst);
            } else {
                refuse("echo_warden_catalyst_inadmissible", &creature);
            }
        }
        let can_receive_loot = sink
            .prey
            .and_then(|states| states.live_stamina(principal.actor, principal.session))
            .is_none_or(oteryn_gameplay_characters::stamina::hunting_loot_allowed);
        if can_receive_loot
            && personal_reward_row.is_none()
            && row.corpse_item.is_some()
            && let Some((kind, _)) = forge_kind
            && let Some(gems) = super::gem_atelier_drops::roll(
                sink.rewards,
                runtime.content_pin().server_artifact_digest(),
                boss_reward_settlement::personal_death_id(facts.death),
                *principal.character.as_bytes(),
                kind.into(),
            )
        {
            corpse_gems = gems;
        }
        if let Some(items) = super::echo_warden::drops::soul_core_drops(
            runtime,
            sink.rewards,
            &creature,
            facts.occurrence,
            matches!(
                forge_kind,
                Some((crate::domain::forge_creature::ForgeCreature::Fiendish, _))
            ),
            can_receive_loot,
        ) {
            callback_loot.extend(items);
        }
    }
    let boss_reward = if let Some(reward) = personal_reward_row {
        let Some(frozen) =
            sink.queue
                .freeze_boss_death(runtime, target, &damage_shares, reward, |member| {
                    creature != cradle_boss()
                        || sink.prey.is_none_or(|states| {
                            states
                                .encounter_phases
                                .cradle_reward_participant(runtime, target, member)
                        })
                })
        else {
            refuse("boss_contribution_unavailable", &creature);
            return;
        };
        // A reward boss has exactly one loot route: the private chests. XP/Bosstiary and
        // the empty physical corpse keep their existing independent owner paths.
        Arc::make_mut(&mut row).loot_table.entries.clear();
        loot_reasons = loot_notice::LootReasons::default();
        Some(frozen)
    } else {
        None
    };
    let entry = PendingKillSettlement {
        mummy_death,
        seasonal_boss,
        spider_death,
        world_change,
        world_encounter,
        boss_reward,
        activity_death,
        forge,
        corpse_bonus_loot: (fiendish_sliver.is_some() || !corpse_gems.is_empty()).then(|| {
            Arc::new(CorpseBonusLoot {
                sliver: fiendish_sliver,
                gems: corpse_gems,
                prepared: OnceLock::new(),
            })
        }),
        echo,
        callback_loot,
        tutorial_loot: Arc::default(),
        source_callback_loot: None,
        task_board_recipients: Arc::default(),
        talisman: Arc::default(),
        grizzly: None,
        objectives: None,
        activity_observed_at: observed_at.filter(|at| at.get() / 1000 == facts.death_at_ms),
        activity_at_death,
        damage_shares,
        death_outfit_grant,
        boss_achievements,
        death_outfit: None,
        prey_checkpoint,
        facts,
        creature,
        row: Some(row),
        world_loot_exclusion,
        soulpit_experience: None,
        encounter_experience: None,
        bosstiary_only: None,
        boss_slot_bonuses: Arc::new(OnceLock::new()),
        boss_pity: Arc::new(OnceLock::new()),
        boss_reward_plan: Arc::default(),
        ground,
        target,
        source_death_pending: false,
        source_drop_rates: None,
        prepared_experience: Arc::default(),
        prepared_loot: Arc::default(),
        loot_words: Arc::new(loot_notice::LootWords::new(loot_reasons)),
        experience_route: Arc::default(),
        recorded_corpse: Arc::default(),
        boss_clock_settled: Arc::default(),
        boss_clock_only: false,
        source_completion: None,
        no_progression_logged: false,
    };
    accept_encounter_kill(runtime, sink.queue, sink.prey, entry, lethal_unix_micros);
}

/// Crystal 201189f player.cpp:6584-6607,12932-12936: only the non-summon stack-40
/// death grants XP and weapon points. No ordinary corpse Item or progression callback.
fn record_soulpit_kill(
    runtime: &mut ChannelRuntimeV1,
    sink: KillSink<'_>,
    target: ExactActorRef,
    lethal: CapturedRewardPrincipal,
    now_ms: u64,
    observed_at: Option<oteryn_simulation_determinism::SemanticTimeMicros>,
) {
    let Some(tag) = runtime.soulpit_variant(target) else {
        return;
    };
    if tag.stack != crate::domain::soulpit::SoulpitStack::Boss || tag.is_summon {
        return;
    }
    let Ok(snapshot) = runtime.companion_snapshot_including_dead(target) else {
        return;
    };
    let creature = snapshot.state.policy.definition_key.clone();
    let Some(amount) = sink
        .rewards
        .encounter_facts(&creature)
        .and_then(|facts| facts.experience)
        .and_then(|base| tag.experience(base).ok())
        .and_then(|amount| i64::try_from(amount).ok())
    else {
        return;
    };
    let pin = runtime.content_pin();
    let hex = |bytes: [u8; 32]| bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
    let ground = DeathGroundContext {
        boss_spawn: None,
        map_revision: format!("sha256:{}", hex(pin.map_revision_digest())),
        content_revision: format!("sha256:{}", hex(pin.server_artifact_digest())),
        ruleset_revision: crate::interaction_chest_use::entry_chest::RULESET_REVISION.into(),
        sim_revision: crate::interaction_chest_use::entry_chest::SIM_REVISION.into(),
        native_room_placement_context: pin.frame_binding_digest().to_vec(),
    };
    let mut death = runtime.borrow_combat_death();
    let Ok(top) = death.top_damage_contributor(target) else {
        return;
    };
    let (principal, last_damage) = top.present().map_or((lethal, Some(now_ms)), |winner| {
        (
            CapturedRewardPrincipal {
                character: winner.character,
                lease_generation: winner.lease_generation,
                session: winner.session,
                actor: winner.actor,
            },
            winner.last_damage_at_ms,
        )
    });
    if crate::combat::project_fixed_one_creature_death(&mut death, target).is_err() {
        return;
    }
    let Ok(mut facts) =
        capture_projected_death_facts(&mut death, target, principal, last_damage, now_ms)
    else {
        return;
    };
    facts.died_at_unix_ms = u64::try_from(
        oteryn_gameplay_foundation::scheduled_events::current_unix_micros().div_euclid(1000),
    )
    .unwrap_or(0);
    let Ok(shares) = death.reward_damage_shares(target) else {
        return;
    };
    sink.queue
        .freeze_proficiency(runtime, target, facts.occurrence, &shares, top.is_gone());
    let mut entry = PendingKillSettlement::without_materialization(
        facts,
        creature,
        None,
        ground,
        target,
        Some(observed_at.unwrap_or_else(|| {
            oteryn_simulation_determinism::SemanticTimeMicros::from_micros(
                now_ms.saturating_mul(1000),
            )
        })),
    );
    entry.soulpit_experience = Some(oteryn_simulation_determinism::ExactI64::new(amount));
    entry.activity_at_death = Some(sink.activity.to_vec());
    entry.damage_shares = shares;
    accept_encounter_kill(runtime, sink.queue, sink.prey, entry, None);
}

/// Append `entry` to `queue`. Once the queue accepts it (queued or parked), pin its killed
/// actor's corpse projection, so no later death evicts it before the settle binds the committed
/// corpse (Codex 4248192466). A duplicate keeps the pin its first append took; a kill the full
/// queue refuses pins nothing. Runs under the runtime lock and the `attack` guard.
#[cfg(test)]
fn accept_kill(
    runtime: &mut ChannelRuntimeV1,
    queue: &KillSettlementQueue,
    entry: PendingKillSettlement,
) -> AppendOutcome {
    accept_encounter_kill(runtime, queue, None, entry, None)
}

fn accept_encounter_kill(
    runtime: &mut ChannelRuntimeV1,
    queue: &KillSettlementQueue,
    states: Option<&super::actor_spell::ChannelSpellStates>,
    mut entry: PendingKillSettlement,
    lethal_unix_micros: Option<i64>,
) -> AppendOutcome {
    queue.state().prune_source_refusals(runtime);
    // A source-controlled lethal publication already reserved its deferred
    // task in the canonical carrier FIFO. Hold the ordinary reward entry
    // before append/take can reserve capacity from the pre-BEGIN profile.
    // Rowless source deaths remain in that FIFO independently of this queue.
    entry.source_death_pending = match runtime.source_creature_death_pending(entry.target) {
        Ok(pending) => pending,
        Err(_) => {
            refuse("source_death_owner_unavailable", &entry.creature);
            return AppendOutcome::Full;
        }
    };
    if entry.soulpit_experience.is_none() {
        let room_source = states.and_then(|states| {
            states
                .encounter_phases
                .room_source(runtime, entry.facts.death)
        });
        super::grizzly_kills::capture(
            runtime,
            queue,
            &mut entry,
            lethal_unix_micros,
            room_source.as_deref(),
        );
        super::quest_kill_objectives::capture(runtime, queue, states, &mut entry);
    }
    if REWARDS.library_roster.contains(&entry.creature) {
        let roster = states.and_then(|states| {
            states
                .encounter_phases
                .library_terminal_roster(runtime, entry.target)
        });
        super::grizzly_kills::retain_library_room_credit(
            &mut entry,
            roster.as_deref().unwrap_or_default(),
        );
    }
    if let Some(outfit) = death_outfit_key(&entry.creature) {
        let recipients = capture_present_damagers(runtime, entry.target);
        if !recipients.is_empty() {
            entry.death_outfit = Some(Arc::new(DeathOutfit { outfit, recipients }));
        }
    }
    super::quest_death_loot::capture(&mut entry);
    if entry.creature == REWARDS.tutorial {
        entry.tutorial_loot = queue.freeze_tutorial_loot(runtime, entry.target);
    }
    if let Some(states) = states {
        states
            .encounter_phases
            .capture_terminal(runtime, states, &mut entry);
    }

    let target = entry.target;
    let creature = entry.creature.clone();
    let sequence_death = entry
        .grizzly
        .as_ref()
        .filter(|frozen| frozen.sequence_terminal)
        .map(|_| entry.facts.death);
    let outcome = queue.append(entry);
    if let (AppendOutcome::Full, Some(states), Some(death)) = (&outcome, states, sequence_death) {
        states
            .encounter_phases
            .finish_sequence_death(target, death, false);
    }
    match &outcome {
        AppendOutcome::Queued | AppendOutcome::Parked(_) => {
            // The pins become those of the held entries, at most KILLRW-RL-01, so this one
            // fits: an entry freed without a settle (`principal_gone`) loses its pin, and one
            // requeued after its final settle released it (a cancelled drain) regains it.
            let held = queue.held_targets();
            runtime.retain_corpse_projection_pins(&held);
            for actor in held {
                if let Err(error) = runtime.pin_corpse_projection(actor)
                    && actor == target
                {
                    operator_event(&format!(
                        "kill_reward_corpse_unpinned creature={creature} reason={error:?}"
                    ));
                }
            }
        }
        AppendOutcome::Duplicate => {}
        AppendOutcome::Full => refuse("queue_full", &creature),
    }
    outcome
}

/// Codex 4248192466: a final settle releases the pin its acceptance took, after its corpse bind.
/// A Retry requeues the entry, which keeps the pin.
fn release_settled_corpse(
    runtime: &mut ChannelRuntimeV1,
    entry: &PendingKillSettlement,
    verdict: SettleVerdict,
) {
    if verdict == SettleVerdict::Final {
        runtime.unpin_corpse_projection(entry.target);
    }
}

/// §1.4: every lethal effect of a committed or replayed spell batch.
pub fn record_batch_kills(
    runtime: &mut ChannelRuntimeV1,
    sink: KillSink<'_>,
    receipt: &CombatBatchReceipt,
    now_ms: u64,
) {
    sink.queue.boss_spell_contribution(runtime, receipt);
    let observed_at = runtime.committed_spell_batch_time(receipt).ok().flatten();
    let now_ms = observed_at.map_or(now_ms, |at| at.get() / 1_000);
    let session = receipt.command.game_session_id();
    for effect in &receipt.effects {
        if effect.health.is_none_or(|health| health.health_after > 0) {
            continue;
        }
        let Ok(lease) = runtime.bound_attacker_lease(receipt.caster, session) else {
            continue;
        };
        let lethal = CapturedRewardPrincipal {
            character: lease.character_id(),
            lease_generation: lease.generation(),
            session,
            actor: receipt.caster,
        };
        record_creature_kill(runtime, sink, effect.target, lethal, now_ms, observed_at);
    }
}

/// Whether a settle reached its final result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettleVerdict {
    Final,
    /// The outcome is unknown: the entry is requeued and the pass stops.
    Retry,
}

/// One settle's result as the drain needs it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SettleReport {
    pub verdict: SettleVerdict,
    /// §1.5: XP and Bestiary found no progression binding.
    pub no_progression: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DrainOutcome {
    Drained,
    /// An entry's outcome is unknown or its MINTs wait for capacity; it stays queued.
    Deferred,
}

/// The durable half of a drain. Called with no channel guard held.
pub trait KillSettle {
    async fn settle(
        &self,
        entry: &PendingKillSettlement,
        inflight_before: usize,
    ) -> Result<SettleReport, DurabilityError>;
}

/// Settle `session`'s entries at `lease_generation` one at a time. The `attack` guard is held
/// only to take and to finish or requeue an entry, never across `settler`.
#[cfg(test)]
pub async fn drain_session_kills(
    attack: &AsyncMutex<ChannelAttackStates>,
    session: GameSessionId,
    lease_generation: u64,
    settler: &impl KillSettle,
) -> DrainOutcome {
    loop {
        let taken = attack.lock().await.kills().take(session, lease_generation);
        let mut taken = match taken {
            TakeOutcome::Empty => return DrainOutcome::Drained,
            TakeOutcome::CapacityWait => return DrainOutcome::Deferred,
            TakeOutcome::Taken(taken) => taken,
        };
        let Some(entry) = taken.entry() else {
            return DrainOutcome::Drained;
        };
        let report = match settler.settle(entry, taken.inflight_before()).await {
            Ok(report) => report,
            Err(_) => {
                taken.requeue();
                return DrainOutcome::Deferred;
            }
        };
        if report.no_progression
            && let Some(creature) = taken.mark_no_progression_logged()
        {
            refuse("no_progression_binding", &creature);
        }
        let _attack = attack.lock().await;
        match report.verdict {
            SettleVerdict::Final => taken.finish(),
            SettleVerdict::Retry => {
                taken.requeue();
                return DrainOutcome::Deferred;
            }
        }
    }
}

/// The result of [`KillSettlementQueue::seal`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Seal {
    /// The principal is marked `releasing`, and the caller holds the mark.
    Sealed(KillReleaseMark),
    /// An entry of the principal was appended after the drain's last take.
    Queued,
    /// Another drain is settling an entry of the principal.
    InFlight,
}

/// The end of a release handshake's steps 1–4 (§1.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KillRelease {
    /// Send the transaction, then report its outcome with [`KillReleaseMark::settle`]. No mark
    /// is held when the session is already terminal.
    Send(Option<KillReleaseMark>),
    /// Step 1 met an unknown outcome or a `capacity_wait`: nothing is marked and the
    /// transaction must not be sent.
    Deferred,
}

/// The terminal release transaction's outcome as step 5 reads it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReleaseEnd {
    /// `session_state = 3`.
    Committed,
    /// The session did not end.
    Retryable,
    /// The outcome is unknown: the mark and the parked entries stay for the next attempt.
    Unknown,
}

/// One release's hold on a principal's mark: the mark's identity and the release's own slot,
/// from [`KillSettlementQueue::seal`]. Every later step presents it, and acts only on that mark
/// and slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KillReleaseMark {
    principal: Principal,
    mark: u64,
    slot: u64,
}

impl KillReleaseMark {
    /// §1.3 step 5 of the release holding the mark, in one `attack` critical section. Called
    /// once per completed release handshake that returned the mark.
    pub fn settle(self, queue: &KillSettlementQueue, end: ReleaseEnd) {
        match end {
            ReleaseEnd::Committed => queue.release_committed(self, true),
            ReleaseEnd::Retryable => queue.release_failed(self, true),
            ReleaseEnd::Unknown => queue.release_unknown(self),
        }
    }

    /// Step 5 from a durable reconcile after the hold was given up to an unknown outcome.
    pub fn reconcile(self, queue: &KillSettlementQueue, end: ReleaseEnd) {
        match end {
            ReleaseEnd::Committed => queue.release_committed(self, false),
            ReleaseEnd::Retryable => queue.release_failed(self, false),
            ReleaseEnd::Unknown => {}
        }
    }

    /// The released actor slot is removed.
    pub fn forget(self, queue: &KillSettlementQueue) {
        queue.forget_released(self);
    }
}

/// §1.3 steps 1–4: drain, seal, then move the mark to `committing`, returning to the drain
/// while the seal finds a queued entry or a park in phase `sealed` aborts the commit point.
/// Each return needs a new kill for this principal, so the loop advances with the game. An
/// entry another drain is settling defers the release, which the caller retries behind its
/// backoff instead of waiting on that settle. No guard is held across a settle or on return.
#[cfg(test)]
pub async fn release_handshake(
    attack: &AsyncMutex<ChannelAttackStates>,
    session: GameSessionId,
    lease_generation: u64,
    settler: &impl KillSettle,
) -> KillRelease {
    let principal = (session, lease_generation);
    loop {
        if drain_session_kills(attack, session, lease_generation, settler).await
            == DrainOutcome::Deferred
        {
            return KillRelease::Deferred;
        }
        let hold = match attack.lock().await.kills().seal(principal) {
            Seal::Sealed(hold) => hold,
            Seal::Queued => continue,
            Seal::InFlight => return KillRelease::Deferred,
        };
        if attack.lock().await.kills().commit_point(hold) {
            return KillRelease::Send(Some(hold));
        }
    }
}
/// An unknown durable outcome: the write may or may not have committed, or capacity freed later
/// may admit it. An exhausted MINT work budget is terminal.
fn loot_waits_for_capacity(error: &CombatDeathRewardLootError) -> bool {
    matches!(
        error,
        CombatDeathRewardLootError::Capacity(_)
            | CombatDeathRewardLootError::Corpse(ItemMintError::CapacityExceeded)
    )
}
/// The result of [`bind_settled_corpse`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CorpseBind {
    /// The projected corpse names the committed corpse Item (or already did).
    Bound,
    /// The settle committed no corpse (its plan, capacity or corpse MINT was refused), so there
    /// is nothing to bind.
    NoCorpse,
    /// The Channel refused the binding; the durable Items are unchanged.
    Refused(CarrierError),
}
/// MAP-ITEM-REF-1 Part B (D607): after the settle commits the corpse Ground MINT, bind that Item
/// to the killed actor's committed corpse projection, so domain 1 shows the corpse and USE and
/// command 9 reach its contents. Runtime memory only: it writes nothing durable, and a replayed
/// settle carries the same committed Item, which binds idempotently. The projection is per
/// generation (D52), so a corpse of another world, Channel or scope generation is refused.
pub fn bind_settled_corpse(
    runtime: &mut ChannelRuntimeV1,
    entry: &PendingKillSettlement,
    loot: &Result<Option<CommittedCorpseLoot>, CombatDeathRewardLootError>,
) -> CorpseBind {
    // A loot entry's refused MINT still leaves the corpse committed (D52).
    let committed = match loot {
        Ok(Some(loot)) => &loot.corpse,
        Err(CombatDeathRewardLootError::Mint(_, corpse)) => corpse,
        Ok(None) | Err(_) => return CorpseBind::NoCorpse,
    };
    let Some(row) = &entry.row else {
        return CorpseBind::NoCorpse;
    };
    let Some(corpse) = &row.corpse_item else {
        return CorpseBind::NoCorpse;
    };
    match runtime.bind_corpse_item(
        entry.target,
        committed.item_instance_id,
        &corpse.family,
        &corpse.production_key,
        &corpse.revision_ref,
    ) {
        Ok(()) => CorpseBind::Bound,
        Err(error) => CorpseBind::Refused(error),
    }
}
fn xp_retryable(
    xp: &Result<
        crate::durability::character_progression::ExperienceCommitOutcome,
        CombatDeathRewardXpError,
    >,
) -> bool {
    matches!(
        xp,
        Err(CombatDeathRewardXpError::Progression(
            CharacterProgressionError::Unavailable(_)
        ))
    )
}

fn classify(
    creature: &str,
    outcome: &mut Result<CreatureDeathRewardWithBestiaryOutcome, CreatureDeathRewardAdmissionError>,
) -> Result<SettleReport, DurabilityError> {
    let report = |verdict, no_progression| {
        Ok(SettleReport {
            verdict,
            no_progression,
        })
    };
    let outcome = match outcome {
        Ok(outcome) => outcome,
        Err(CreatureDeathRewardAdmissionError::PrincipalMismatch) => {
            refuse("principal_gone", creature);
            return report(SettleVerdict::Final, false);
        }
        Err(CreatureDeathRewardAdmissionError::Limit(error)) => {
            refuse(&format!("limit:{error}"), creature);
            return report(SettleVerdict::Final, false);
        }
    };
    let rewards = &mut outcome.rewards;
    // Leave the committed part of a partial MINT available for local corpse binding.
    let failures = [
        match &mut rewards.loot {
            Err(
                CombatDeathRewardLootError::Corpse(ItemMintError::Unavailable(error))
                | CombatDeathRewardLootError::Mint(ItemMintError::Unavailable(error), _),
            ) => Some(error),
            _ => None,
        },
        match &mut rewards.xp {
            Err(CombatDeathRewardXpError::Progression(CharacterProgressionError::Unavailable(
                error,
            ))) => Some(error),
            _ => None,
        },
        match &mut outcome.bestiary {
            Err(CombatDeathRewardBestiaryError::Progress(BestiaryProgressError::Unavailable(
                error,
            ))) => Some(error),
            _ => None,
        },
        match &mut outcome.bosstiary {
            Err(CharacterProgressionError::Unavailable(error)) => Some(error),
            _ => None,
        },
    ];
    if let Some(error) = failures
        .into_iter()
        .flatten()
        .min_by_key(|error| !error.is_holder_unavailable())
    {
        return Err(std::mem::replace(error, DurabilityError::Unavailable));
    }
    let no_progression = matches!(
        rewards.xp,
        Err(CombatDeathRewardXpError::NoProgressionBinding)
    );
    if rewards.loot.as_ref().is_err_and(loot_waits_for_capacity) {
        return report(SettleVerdict::Retry, no_progression);
    }
    if let Err(error) = &rewards.loot {
        operator_event(&format!(
            "kill_reward_loot_failed creature={creature} reason={error:?}"
        ));
    }
    if let Err(error) = &rewards.xp
        && !no_progression
        && !matches!(error, CombatDeathRewardXpError::NoExperienceAward)
    {
        operator_event(&format!(
            "kill_reward_xp_failed creature={creature} reason={error:?}"
        ));
    }
    if let Err(error) = &outcome.bosstiary {
        operator_event(&format!(
            "kill_reward_bosstiary_failed creature={creature} reason={error:?}"
        ));
    }
    if let Err(error) = &outcome.bestiary
        && !matches!(error, CombatDeathRewardBestiaryError::NoProgressionBinding)
    {
        operator_event(&format!(
            "kill_reward_bestiary_failed creature={creature} reason={error:?}"
        ));
    }
    report(SettleVerdict::Final, no_progression)
}
impl ComposedFreshAdmission<'_, '_, '_> {
    /// The active generation's reward rows; empty without an active native gameplay pin, so
    /// every kill then refuses `no_loot_binding`.
    pub(super) fn reward_table(&self) -> &CreatureRewardTable {
        static EMPTY: std::sync::LazyLock<CreatureRewardTable> =
            std::sync::LazyLock::new(CreatureRewardTable::default);
        self.active_generation
            .and_then(|generation| generation.native_gameplay())
            .map_or(&EMPTY, |gameplay| gameplay.reward_table())
    }
    /// §1.4: record the kills of committed or replayed spell batches, under the caller's
    /// `runtime` and `spell_states` guards; `attack` is locked after them.
    pub(super) async fn record_spell_kills<'r>(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &super::actor_spell::ChannelSpellStates,
        receipts: impl Iterator<Item = &'r CombatBatchReceipt>,
    ) {
        let attack = self.states.attack.lock().await;
        self.record_spell_kills_locked(&attack, states, runtime, receipts);
    }
    /// [`Self::record_spell_kills`] under an attack-state guard the caller already holds, so a
    /// writer can take the guard before it releases its cancellation-safe attempt.
    pub(super) fn record_spell_kills_locked<'r>(
        &self,
        attack: &ChannelAttackStates,
        states: &super::actor_spell::ChannelSpellStates,
        runtime: &mut ChannelRuntimeV1,
        receipts: impl Iterator<Item = &'r CombatBatchReceipt>,
    ) {
        let activity = attack.shared_experience_cells();
        attack
            .kills()
            .bind_kill_notices(&self.states.server_messages);
        let sink = KillSink {
            prey: Some(states),
            activity: &activity,
            queue: attack.kills(),
            rewards: self.reward_table(),
            charms: Some(self.imported_charms),
        };
        let now_ms = self.owner_now().get() / 1_000;
        for receipt in receipts {
            record_batch_kills(runtime, sink, receipt, now_ms);
        }
    }
    /// Settle earlier deaths before a Task Board or EXTRA equipment mutation can
    /// change active tasks or talisman eligibility. The returned lane closes the gap:
    /// a death appended during that gap defers the command before it can write.
    pub(super) async fn task_board_lane_after_kills(
        &self,
    ) -> super::CheckoutOutcome<Option<crate::durability::spell_owner_commit::SpellLanePermit>>
    {
        use crate::durability::{CheckoutOutcome, DurabilityError};
        let Some(principals) = self.states.attack.lock().await.kills().pending_principals() else {
            return CheckoutOutcome::Failed(DurabilityError::Unavailable);
        };
        for session in principals {
            match self.drain_kill_rewards_typed(session).await {
                Ok(DrainOutcome::Drained) => {}
                Err(busy) => return CheckoutOutcome::Busy(busy),
                Ok(DrainOutcome::Deferred) => {
                    return CheckoutOutcome::Acquired(None);
                }
            }
        }
        let permit = match self.try_spell_lane_permit().await.checkout_outcome() {
            CheckoutOutcome::Acquired(permit) => permit,
            CheckoutOutcome::Busy(busy) => return CheckoutOutcome::Busy(busy),
            CheckoutOutcome::Failed(error) => return CheckoutOutcome::Failed(error),
        };
        if self.states.attack.lock().await.kills().has_pending() {
            return CheckoutOutcome::Acquired(None);
        }
        CheckoutOutcome::Acquired(Some(permit))
    }

    fn kill_reward_deferred(&self, stage: &str, target: Option<ExactActorRef>) -> DrainOutcome {
        let corpse_pinned = target.and_then(|target| {
            self.runtime
                .try_lock()
                .ok()
                .map(|runtime| runtime.corpse_projection_pinned(target))
        });
        operator_event(&format!(
            "event=kill_reward_deferred stage={stage} corpse_pinned={corpse_pinned:?}"
        ));
        DrainOutcome::Deferred
    }

    /// Drain in death-admission order, including other principals: a shared member's
    /// bounty may be changed by any earlier kill. Each entry gets its own current
    /// fence, and no later entry passes an in-flight, parked or retrying predecessor.
    pub(super) async fn drain_kill_rewards(&self, session: GameSessionId) -> DrainOutcome {
        match self.drain_kill_rewards_typed(session).await {
            Ok(outcome) => outcome,
            Err(busy) => {
                super::flag_busy(busy);
                DrainOutcome::Deferred
            }
        }
    }

    /// The kill queue's turn in one combat refresh. Every step of a settlement takes the holder
    /// with a single attempt, which has no place in the holder order, so on a busy Channel a
    /// kill could be refused at some step in every refresh. A drain that a busy holder refused
    /// takes one place for the Channel's kill queue. The place stays over later refreshes until
    /// it was served, because the wait for a turn may be longer than one refresh; the time for
    /// the settlement ([`KILL_REWARD_TURN`]) starts only with the turn. A step refused in it
    /// waits and is tried again by itself. The turn counts once per refresh, not per kill, and
    /// one connection of the Channel takes it at a time.
    pub(super) async fn refresh_kill_rewards(&self, session: GameSessionId) {
        let kept = self
            .states
            .kill_reward_turn
            .try_lock()
            .is_ok_and(|place| place.is_some());
        if !kept {
            let (outcome, busy) =
                super::observe_parking(Box::pin(self.drain_kill_rewards(session))).await;
            if busy.is_none() || outcome == DrainOutcome::Drained {
                return;
            }
        }
        // Another connection has the turn and names its own end.
        let Ok(mut place) = self.states.kill_reward_turn.try_lock() else {
            return;
        };
        if !self.states.attack.lock().await.kills().has_pending() {
            *place = None;
            return;
        }
        if place.is_none() {
            *place = self.root.holder_place();
        }
        let Some(kept) = place.as_ref() else {
            self.kill_reward_deferred("holder_queue_full", None);
            return;
        };
        let turn_by = tokio::time::Instant::now() + super::attack::COMBAT_REFRESH;
        let settled = self
            .root
            .attend_holder_place(
                kept,
                turn_by + KILL_REWARD_TURN,
                Box::pin(self.settle_kills_in_turn(session, turn_by)),
            )
            .await;
        match settled {
            Ok(()) => *place = None,
            Err(stage) => {
                self.kill_reward_deferred(&stage, None);
            }
        }
    }

    /// Runs under the kill queue's holder place. The error names why the place is still needed.
    async fn settle_kills_in_turn(
        &self,
        session: GameSessionId,
        turn_by: tokio::time::Instant,
    ) -> Result<(), std::borrow::Cow<'static, str>> {
        use tokio::time::Instant;
        let _demand = self.root.foreground_demand().ok();
        if !self.wait_kill_turn(Instant::now(), turn_by).await {
            return Err("no_holder".into());
        }
        if Instant::now() >= turn_by {
            return Err("holder_wait".into());
        }
        let until = Instant::now() + KILL_REWARD_TURN;
        loop {
            let ((outcome, busy), refused) = crate::durability::DurabilityRoot::with_step_turns(
                until,
                super::observe_parking(crate::durability::with_holder_deadline(
                    until,
                    self.drain_kill_rewards(session),
                )),
            )
            .await;
            if let Some(step) = refused {
                return Err(format!("{}:{}", step.file(), step.line()).into());
            }
            if busy.is_none() || outcome == DrainOutcome::Drained {
                return Ok(());
            }
            let now = Instant::now();
            let latest = (now + super::RECONCILE_BACKOFF).min(until);
            if !self
                .wait_kill_turn(now + super::HOLDER_RETRY_FLOOR, latest)
                .await
            {
                return Err("no_holder".into());
            }
            if Instant::now() >= until {
                return Err("turn_over".into());
            }
        }
    }

    /// `false` when the root has no live holder and does not get one before `latest`.
    async fn wait_kill_turn(
        &self,
        earliest: tokio::time::Instant,
        latest: tokio::time::Instant,
    ) -> bool {
        self.root.wait_holder_turn(earliest, latest).await
            || matches!(
                tokio::time::timeout_at(latest, self.root.await_ready()).await,
                Ok(Ok(()))
            )
    }

    pub(super) async fn drain_committed_cast_rewards(&self, session: GameSessionId) {
        super::without_command_parking(async {
            #[cfg(test)]
            if let Ok(Some(barrier)) =
                CAST_REWARD_CHECKOUT.try_with(|barrier| barrier.borrow_mut().take())
            {
                barrier.0.notify_one();
                barrier.1.notified().await;
                let checkout = self.root.checkout_semantic_pass().checkout_outcome();
                assert!(
                    matches!(checkout, crate::durability::CheckoutOutcome::Busy(_)),
                    "the post-cast reward checkout must see the held pass"
                );
                if let crate::durability::CheckoutOutcome::Busy(busy) = checkout {
                    super::flag_busy(busy);
                }
                return;
            }
            let _ = self.drain_kill_rewards(session).await;
        })
        .await;
    }

    #[cfg(test)]
    pub(super) async fn with_cast_reward_holder_busy_for_test<F: std::future::Future>(
        &self,
        operation: F,
    ) -> Result<F::Output, crate::durability::DurabilityError> {
        use crate::durability::DurabilityError;
        let barrier = Arc::new((tokio::sync::Notify::new(), tokio::sync::Notify::new()));
        let operation = CAST_REWARD_CHECKOUT.scope(
            std::cell::RefCell::new(Some(Arc::clone(&barrier))),
            operation,
        );
        let contention = async {
            barrier.0.notified().await;
            let held = self.root.issue_ready_semantic_pass().await?;
            barrier.1.notify_one();
            tokio::time::sleep(super::COMMAND_HOLDER_WINDOW).await;
            held.run(|_, _| Box::pin(async { Ok(()) })).await
        };
        let (result, returned) = tokio::time::timeout(std::time::Duration::from_secs(12), async {
            tokio::join!(operation, contention)
        })
        .await
        .map_err(|_| DurabilityError::RootPassDeadlineExceeded)?;
        returned?;
        Ok(result)
    }

    pub(super) async fn drain_kill_rewards_typed(
        &self,
        _session: GameSessionId,
    ) -> Result<DrainOutcome, crate::durability::HolderBusy> {
        if !self.drain_native_quest_hits_typed().await? {
            return Ok(self.kill_reward_deferred("native_quest_hits", None));
        }
        for _ in 0..KILLRW_RL_01_UNSETTLED_ENTRIES_PER_CHANNEL_MAX {
            let head = self.states.attack.lock().await.kills().ordered_head();
            let head = match head {
                Ok(Some(head)) => head,
                Ok(None) => return self.reconcile_boss_achievement_queue_typed().await,
                Err(()) => return Ok(self.kill_reward_deferred("ordered_head", None)),
            };
            let principal = head.principal;
            let current = if head.boss_clock_only {
                None
            } else {
                match self.current_quest_fence_durable(principal.0).await {
                    Ok(fence) => fence,
                    Err(error) => {
                        if let Some(busy) = error.holder_busy() {
                            return Err(busy);
                        }
                        return Ok(self.kill_reward_deferred("quest_fence", None));
                    }
                }
            };
            let Some(fence) =
                current.filter(|fence| fence.character_lease_generation == principal.1)
            else {
                let queue = self.states.attack.lock().await.kills().clone();
                if let Some(entry) = queue.pending_boss_death(head.death) {
                    let permit = match self.spell_lane_permit().await {
                        Ok(permit) => permit,
                        Err(error) => {
                            return error
                                .holder_busy()
                                .map_or(Ok(self.kill_reward_deferred("boss_clock", None)), Err);
                        }
                    };
                    if !Box::pin(self.settle_boss_clock_without_rewards(&permit, &entry)).await {
                        return Ok(self.kill_reward_deferred("boss_clock", None));
                    }
                    let mut runtime = self.runtime.lock().await;
                    queue.finish_boss_clock_only(head.death);
                    release_settled_corpse(&mut runtime, &entry, SettleVerdict::Final);
                } else if head.boss_clock_only {
                    // A concurrent pass observed the same retained death already settled.
                    queue.finish_boss_clock_only(head.death);
                } else {
                    queue.discard_gone(
                        principal.0,
                        current.map(|fence| fence.character_lease_generation),
                    );
                }
                continue;
            };
            let core_head = match self.states.attack.lock().await.kills().core_head() {
                Ok(Some(core_head)) if core_head.1 == head.death => core_head,
                Ok(_) => continue,
                Err(()) => return Ok(self.kill_reward_deferred("core_head", None)),
            };
            // The actual queued lethal owner clock bounds retained callbacks;
            // an unavailable clock never authorizes skipping a Primal prefix.
            if self.rooms().gate_monster_ai().is_some_and(|room| {
                room.pinned_activity_source_room()
                    == Some(
                        crate::content::bosses::activity_template::PinnedActivitySourceRoom::Primal,
                    )
            }) {
                let Some(cutoff) = core_head.2 else {
                    return Ok(self.kill_reward_deferred("primal_cutoff", Some(core_head.0)));
                };
                if let Err(error) = self
                    .drain_primal_core_prefix(core_head.0, cutoff.get())
                    .await
                {
                    if let Some(busy) = error.holder_busy() {
                        return Err(busy);
                    }
                    return Ok(self.kill_reward_deferred("primal_callbacks", Some(core_head.0)));
                }
            }
            let taken = {
                let attack = self.states.attack.lock().await;
                attack
                    .kills()
                    .discard_gone(principal.0, Some(fence.character_lease_generation));
                attack.kills().take_inner(
                    principal.0,
                    fence.character_lease_generation,
                    true,
                    Some(core_head.1),
                )
            };
            let mut taken = match taken {
                TakeOutcome::Empty => continue,
                // Crystal settles onDeath and the reward on the death itself:
                // a held source death task is driven here, then retaken.
                TakeOutcome::CapacityWait => {
                    let source_death_pending = self
                        .runtime
                        .lock()
                        .await
                        .has_pending_source_creature_deaths();
                    if source_death_pending {
                        use super::source_death::{KillDrainError, KillOutcome};
                        match Box::pin(self.drive_head_source_death_durable()).await {
                            Ok(KillOutcome::Worked) => continue,
                            Err(KillDrainError::Busy(busy)) => {
                                return Err(busy);
                            }
                            Err(error) => error.report(),
                            Ok(KillOutcome::Idle) => {}
                        }
                        return Ok(self.kill_reward_deferred(
                            "source_callback_unacknowledged",
                            Some(core_head.0),
                        ));
                    }
                    return Ok(self.kill_reward_deferred("capacity_wait", Some(core_head.0)));
                }
                TakeOutcome::Taken(taken) => taken,
            };
            let Some(entry) = taken.entry() else {
                return Ok(self.kill_reward_deferred("missing_taken_entry", Some(core_head.0)));
            };
            if !self
                .settle_quest_encounter_death(entry.target, &entry.creature, entry.facts.corpse)
                .await
            {
                taken.requeue();
                return Ok(self.kill_reward_deferred("quest_encounter_death", Some(core_head.0)));
            }
            let report = DurableKillSettle {
                admission: self,
                fence,
                event_rates: taken.event_rates,
                initial_loot_mints: taken.loot_mints,
            }
            .settle(entry, taken.inflight_before())
            .await;
            let report = match report {
                Ok(report) => report,
                Err(error) => {
                    taken.requeue();
                    if let Some(busy) = error.holder_busy() {
                        return Err(busy);
                    }
                    super::report_checkout_failure(&error);
                    return Ok(self.kill_reward_deferred("settlement_retry", Some(core_head.0)));
                }
            };
            if report.no_progression
                && let Some(creature) = taken.mark_no_progression_logged()
            {
                refuse("no_progression_binding", &creature);
            }
            let _attack = self.states.attack.lock().await;
            match report.verdict {
                SettleVerdict::Final => taken.finish(),
                SettleVerdict::Retry => {
                    taken.requeue();
                    return Ok(self.kill_reward_deferred("settlement_retry", Some(core_head.0)));
                }
            }
        }
        if self.states.attack.lock().await.kills().has_pending() {
            Ok(self.kill_reward_deferred("drain_limit", None))
        } else {
            Ok(DrainOutcome::Drained)
        }
    }

    pub(super) async fn reconcile_boss_achievement_queue(&self) -> DrainOutcome {
        self.reconcile_boss_achievement_queue_typed()
            .await
            .unwrap_or(DrainOutcome::Deferred)
    }

    pub(super) async fn reconcile_boss_achievement_queue_typed(
        &self,
    ) -> Result<DrainOutcome, crate::durability::HolderBusy> {
        use std::sync::atomic::Ordering;
        let reconciled = &self.states.boss_achievement_reconciled;
        if reconciled.load(Ordering::Acquire) {
            return Ok(DrainOutcome::Drained);
        }
        let binding = self.runtime.lock().await.binding();
        let budget = super::AdmissionRetryBudget::for_command(self.root);
        for _ in 0..KILLRW_RL_01_UNSETTLED_ENTRIES_PER_CHANNEL_MAX {
            // One lane turn per pass: casts and swings run between two passes, and a kill
            // they make settles first.
            let permit = match self.queued_spell_lane().await {
                Ok(permit) => permit,
                Err(error) => {
                    return error.holder_busy().map_or(
                        Ok(self.kill_reward_deferred("boss_achievement_lane", None)),
                        Err,
                    );
                }
            };
            if reconciled.load(Ordering::Acquire) {
                return Ok(DrainOutcome::Drained);
            }
            if self.states.attack.lock().await.kills().has_pending() {
                return Ok(self.kill_reward_deferred("boss_achievement_pending_kill", None));
            }
            match self
                .root
                .reconcile_boss_death_achievement(
                    self.character,
                    self.holder,
                    binding.runtime_scope(),
                    binding.scope_generation(),
                )
                .await
            {
                Ok(true) => {
                    reconciled.store(true, Ordering::Release);
                    return Ok(DrainOutcome::Drained);
                }
                Ok(false) => {}
                Err(error) => {
                    let Some(busy) = error.holder_busy() else {
                        return Ok(self.kill_reward_deferred("boss_achievement_reconcile", None));
                    };
                    // Under the lane the pass is one attempt. The place in the queue is waited
                    // for without it; background work may take none and ends here.
                    drop(permit);
                    if !budget
                        .retries_unavailable(super::AdmissionRefusal::Unavailable)
                        .await
                    {
                        return Err(busy);
                    }
                }
            }
        }
        Ok(self.kill_reward_deferred("boss_achievement_drain_limit", None))
    }

    pub(super) async fn drain_released_boss_clocks(&self) {
        let session = self
            .states
            .attack
            .lock()
            .await
            .kills()
            .state()
            .queued
            .iter()
            .find(|entry| entry.boss_clock_only)
            .map(|entry| entry.facts.principal.session);
        if let Some(session) = session {
            let _ = Box::pin(self.drain_kill_rewards(session)).await;
        }
    }

    async fn settle_boss_clock_without_rewards(
        &self,
        permit: &crate::durability::spell_owner_commit::SpellLanePermit,
        entry: &PendingKillSettlement,
    ) -> bool {
        let Some(boss) = entry.pending_boss_clock() else {
            return true;
        };
        if boss.0.starts_with("qn1.elemental:") {
            let Some((body, race)) = entry.row.as_ref().and_then(|row| {
                row.corpse_item
                    .as_ref()
                    .map(|body| (body, row.race.clone()))
            }) else {
                refuse("elemental_boss_corpse_unavailable", &entry.creature);
                return false;
            };
            let session = DurabilitySession {
                root: self.root,
                authority: self.character,
                node: self.holder,
            };
            match crate::combat::settle_boss_death_corpse(
                permit,
                &session,
                entry.facts,
                &entry.ground,
                body,
                race,
            )
            .await
            {
                Ok(corpse) => {
                    self.states.loop_ground.invalidate();
                    let loot = Ok(Some(CommittedCorpseLoot {
                        corpse,
                        entries: Vec::new(),
                    }));
                    if let CorpseBind::Refused(error) =
                        bind_settled_corpse(&mut *self.runtime.lock().await, entry, &loot)
                    {
                        operator_event(&format!(
                            "elemental_boss_corpse_unbound creature={} reason={error:?}",
                            entry.creature
                        ));
                    }
                }
                Err(error) => {
                    operator_event(&format!("elemental_boss_death_deferred reason={error:?}"));
                    return false;
                }
            }
        } else if let Err(error) = self
            .root
            .settle_open_world_boss_clock(
                permit,
                self.character,
                self.holder,
                entry.facts.death,
                boss.clone(),
            )
            .await
        {
            operator_event(&format!("boss_clock_death_deferred reason={error:?}"));
            return false;
        }
        let _ = entry.boss_clock_settled.set(());
        true
    }

    /// Drain earlier deaths even for a non-damaging shared member before its
    /// terminal release. A prior committing mark only reconciles its own outcome.
    pub(super) async fn seal_kill_rewards(&self, session: GameSessionId) -> KillRelease {
        let fence = match self.current_quest_fence_durable(session).await {
            Ok(Some(fence)) => fence,
            Ok(None) => {
                let clock_pending = self
                    .states
                    .attack
                    .lock()
                    .await
                    .kills()
                    .discard_gone(session, None);
                return if clock_pending
                    && self.drain_kill_rewards(session).await != DrainOutcome::Drained
                {
                    KillRelease::Deferred
                } else {
                    KillRelease::Send(None)
                };
            }
            Err(error) => {
                super::flag_checkout(error);
                return KillRelease::Deferred;
            }
        };
        let principal = (session, fence.character_lease_generation);
        for _ in 0..=KILLRW_RL_01_UNSETTLED_ENTRIES_PER_CHANNEL_MAX {
            {
                // This guard covers the empty global queue check, seal and commit
                // point together; another death cannot slip between them.
                let attack = self.states.attack.lock().await;
                let queue = attack.kills();
                queue.discard_gone(session, Some(principal.1));
                let reconciling = queue.prepare_ordered_release(principal);
                if reconciling || !queue.has_pending() {
                    match queue.seal(principal) {
                        Seal::Sealed(hold) => {
                            if queue.commit_point(hold) {
                                return KillRelease::Send(Some(hold));
                            }
                        }
                        Seal::Queued => {}
                        Seal::InFlight => return KillRelease::Deferred,
                    }
                }
            }
            if self.drain_kill_rewards(session).await != DrainOutcome::Drained {
                return KillRelease::Deferred;
            }
        }
        KillRelease::Deferred
    }
    /// §1.3 step 5 for a release that sent its transaction.
    pub(super) async fn settle_kill_release(&self, mark: Option<KillReleaseMark>, end: ReleaseEnd) {
        if let Some(mark) = mark {
            mark.settle(self.states.attack.lock().await.kills(), end);
        }
    }
    /// Step 5 of a durable reconcile after an unknown outcome gave up the hold.
    pub(super) async fn reconcile_kill_release(
        &self,
        mark: Option<KillReleaseMark>,
        end: ReleaseEnd,
    ) {
        if let Some(mark) = mark {
            mark.reconcile(self.states.attack.lock().await.kills(), end);
        }
    }
    /// The lost epoch was resumed: clear `session`'s marks left by unknown outcomes.
    pub(super) async fn release_orphaned_kills(&self, session: GameSessionId) {
        self.states
            .attack
            .lock()
            .await
            .kills()
            .release_orphaned(session);
    }
    /// The released actor slot is removed: its mark goes.
    pub(super) async fn forget_kill_release(&self, mark: Option<KillReleaseMark>) {
        if let Some(mark) = mark {
            mark.forget(self.states.attack.lock().await.kills());
        }
    }
}
#[derive(Debug)]
struct BossAchievementSettlement {
    work: BossDeathAchievementWork,
    // Once the rewards resolve, a grant-only retry does not need the live corpse.
    settled_rewards: OnceLock<SettleReport>,
}

fn record_settled_boss_rewards(
    entry: &PendingKillSettlement,
    report: SettleReport,
) -> SettleReport {
    if report.verdict == SettleVerdict::Final
        && let Some(achievement) = &entry.boss_achievements
    {
        let _ = achievement.settled_rewards.set(report);
    }
    report
}

fn boss_xp_settled(
    xp: &Result<
        crate::durability::character_progression::ExperienceCommitOutcome,
        CombatDeathRewardXpError,
    >,
) -> bool {
    matches!(
        xp,
        Ok(_)
            | Err(CombatDeathRewardXpError::NoProgressionBinding
                | CombatDeathRewardXpError::NoExperienceAward)
    )
}

#[derive(Debug)]
struct DeathOutfit {
    outfit: &'static str,
    recipients: Vec<BossDeathAchievementRecipient>,
}

fn death_outfit_key(creature: &str) -> Option<&'static str> {
    (creature == REWARDS.outfit_grant[0]).then_some(REWARDS.outfit_grant[1].as_str())
}

fn capture_present_damagers(
    runtime: &ChannelRuntimeV1,
    target: ExactActorRef,
) -> Vec<BossDeathAchievementRecipient> {
    runtime
        .all_source_player_damage_shares(target)
        .into_iter()
        .flatten()
        .filter_map(|share| {
            let (session, lease) = runtime.present_player_lease(share.actor).ok()?;
            if share.total == 0 || lease.character_id() != share.character {
                return None;
            }
            Some(BossDeathAchievementRecipient {
                character_id: crate::domain::CharacterId::from_bytes(*share.character.as_bytes())
                    .ok()?,
                lease_generation: lease.generation(),
                session,
            })
        })
        .collect()
}

/// Crystal's killingLibrary event reads Player IDs from the physical damage map.
fn capture_boss_achievements(
    runtime: &ChannelRuntimeV1,
    target: ExactActorRef,
    creature: &str,
) -> Option<Arc<BossAchievementSettlement>> {
    let boss = BossDeathAchievements::for_creature(creature)?;
    let recipients = capture_present_damagers(runtime, target);
    (!recipients.is_empty()).then(|| {
        Arc::new(BossAchievementSettlement {
            work: BossDeathAchievementWork { boss, recipients },
            settled_rewards: OnceLock::new(),
        })
    })
}

/// Copied Soul War onDeath settles XP before the ordinary drain can take the
/// death. Run the same victory/chest prerequisites first, including the exact
/// late-death classification; the XP transaction keeps its victory gate.
pub(super) async fn prepare_source_boss_victory(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    entry: &PendingKillSettlement,
) -> Result<bool, DurabilityError> {
    admission.settle_activity_boss_defeat(entry).await?;
    admission.prepare_boss_rewards(entry).await
}

struct DurableKillSettle<'s, 'a, 'f, 'g> {
    initial_loot_mints: usize,
    event_rates: oteryn_gameplay_foundation::scheduled_events::EventRates,
    admission: &'s ComposedFreshAdmission<'a, 'f, 'g>,
    fence: crate::durability::character_progression::CurrentCharacterGameplayFence,
}
pub(super) fn progression_failure(error: CharacterProgressionError) -> DurabilityError {
    match error {
        CharacterProgressionError::Unavailable(error) => error,
        _ => DurabilityError::CommitRejected,
    }
}

impl KillSettle for DurableKillSettle<'_, '_, '_, '_> {
    async fn settle(
        &self,
        entry: &PendingKillSettlement,
        inflight_before: usize,
    ) -> Result<SettleReport, DurabilityError> {
        if entry.soulpit_experience.is_some() {
            return self.settle_soulpit(entry).await;
        }
        if let Some(grant) = &entry.death_outfit_grant
            && grant
                .commit(
                    self.admission.root,
                    self.admission.character,
                    self.admission.holder,
                )
                .await
                .is_err()
        {
            return Ok(SettleReport {
                verdict: SettleVerdict::Retry,
                no_progression: false,
            });
        }
        let achievement = entry.boss_achievements.as_deref();
        if achievement.is_some() {
            // A reward writer can leave work even if its caller loses the commit reply.
            self.admission
                .states
                .boss_achievement_reconciled
                .store(false, std::sync::atomic::Ordering::Release);
        }
        let report = if let Some(report) = achievement.and_then(|a| a.settled_rewards.get()) {
            *report
        } else {
            super::hive_shared_kills::settle(self.admission, entry, self.fence)
                .await
                .map_err(progression_failure)?;
            super::grizzly_kills::settle(
                self.admission,
                entry,
                Box::pin(self.settle_durably(entry, inflight_before)),
            )
            .await?
        };
        // The separate idempotent grant may outlive this drain. It can only
        // start after the quest and applicable reward owners finish this death.
        if let Some(achievement) = achievement
            && achievement.settled_rewards.get().is_some()
        {
            self.admission
                .root
                .grant_boss_death_achievements(
                    self.admission.character,
                    self.admission.holder,
                    entry.facts.death,
                    achievement.work.clone(),
                )
                .await?;
        }
        self.admission
            .refresh_native_objective_recipients(entry)
            .await;
        // Hold the corpse pin through all kill descendants and any retained boss clock.
        if report.verdict == SettleVerdict::Final && entry.pending_boss_clock().is_none() {
            release_settled_corpse(
                &mut *self.admission.runtime.lock().await,
                entry,
                report.verdict,
            );
        }
        Ok(report)
    }
}
#[cfg(test)]
tokio::task_local! {
    pub(super) static FORGE_LOOT_CHECKOUT: Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
}
#[cfg(test)]
tokio::task_local! {
    pub(super) static SOULPIT_ANIMUS_CHECKOUT: std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
}

impl DurableKillSettle<'_, '_, '_, '_> {
    async fn settle_soulpit(
        &self,
        entry: &PendingKillSettlement,
    ) -> Result<SettleReport, DurabilityError> {
        let admission = self.admission;
        let permit = admission.spell_lane_permit().await?;
        let mut no_progression = false;
        let principal_gone = admission
            .states
            .attack
            .lock()
            .await
            .kills()
            .state()
            .proficiency_deaths
            .iter()
            .any(|death| death.occurrence == entry.facts.occurrence && death.reward_principal_gone);
        if !principal_gone
            && admission
                .progression_binding(entry.facts.principal.session)
                .is_some()
        {
            let mut entry = entry.clone();
            #[cfg(test)]
            if let Ok(barrier) = SOULPIT_ANIMUS_CHECKOUT.try_with(std::sync::Arc::clone) {
                barrier.0.notify_one();
                barrier.1.notified().await;
            }
            let masteries = admission
                .root
                .read_animus_masteries(admission.character, self.fence.character_id)
                .await
                .map_err(progression_failure)?;
            let base = entry
                .experience()
                .and_then(|xp| u64::try_from(xp.get()).ok())
                .unwrap_or(0);
            let mastered = masteries.iter().any(|key| key == &entry.creature);
            let amount = crate::combat::animus_mastery_experience(base, masteries.len(), mastered);
            let Ok(amount) = i64::try_from(amount) else {
                return Err(DurabilityError::InvalidConfiguration);
            };
            entry.soulpit_experience = Some(oteryn_simulation_determinism::ExactI64::new(amount));
            let party = admission
                .settle_party_experience(&permit, &entry)
                .await
                .map_err(progression_failure)?;
            match party.xp {
                Err(CombatDeathRewardXpError::Progression(error)) => {
                    return Err(progression_failure(error));
                }
                Ok(xp) => admission
                    .states
                    .soul_kills
                    .mark(super::soul_kill_live::soul_hook(&xp)),
                Err(_) => {}
            }
            admission
                .states
                .level_refresh
                .mark(party.leveled.iter().copied());
            admission.states.title_refresh.mark(party.leveled);
        } else if !principal_gone {
            no_progression = true;
        }
        drop(permit);
        admission
            .credit_weapon_proficiency_points(entry, Some(1500))
            .await;
        // Before the body may go: its receipts remember that the kill is counted.
        admission.count_settled_kill(entry, &[]).await;
        release_settled_corpse(
            &mut *admission.runtime.lock().await,
            entry,
            SettleVerdict::Final,
        );
        Ok(SettleReport {
            verdict: SettleVerdict::Final,
            no_progression,
        })
    }

    async fn modified_experience(
        &self,
        entry: &PendingKillSettlement,
        base: i64,
    ) -> Result<oteryn_simulation_determinism::ExactI64, DurabilityError> {
        let admission = self.admission;
        let masteries = admission
            .root
            .read_animus_masteries(admission.character, self.fence.character_id)
            .await
            .map_err(progression_failure)?;
        let mastered = masteries.iter().any(|key| key == &entry.creature);
        let base_xp = u64::try_from(base).unwrap_or(0);
        let animus_xp = animus_mastery_experience(base_xp, masteries.len(), mastered);
        Ok(oteryn_simulation_determinism::ExactI64::new(
            i64::try_from(animus_xp).unwrap_or(i64::MAX),
        ))
    }

    /// W22c: the corpse owner's live Wealth Duplex rolls the creature's base loot once more,
    /// without Gut (Crystal ff7ede59 `ondroploot_wealth_duplex.lua:61-63`, `gut = false`). The
    /// extra MINTs are reserved first; `false` waits for scope room. A roll that cannot fit even
    /// an idle scope is left out, so the kill still settles.
    async fn wealth_duplex(
        &self,
        entry: &PendingKillSettlement,
        row: &CreatureRewardRow,
        base: &CreatureRewardRow,
        loot_table: &mut oteryn_gameplay_items::loot_plan::LootTableDefinition,
        inflight_before: usize,
    ) -> bool {
        let entropy = u64::from_be_bytes(
            entry.facts.death.world_id().as_bytes()[8..]
                .try_into()
                .unwrap_or_default(),
        ) ^ entry.facts.death.actor_local_generation();
        let draw =
            u8::try_from(crate::domain::uniform_draw::uniform_draw(entropy, 0, 100)).unwrap_or(100);
        let rolls = oteryn_gameplay_items::loot_plan::wealth_duplex_extra_rolls(1, draw);
        let mut extended = loot_table.clone();
        for _ in 0..rolls {
            let mut extra: Vec<_> =
                orc_sam_backpack::ordinary_entries(&entry.creature, &base.loot_table.entries)
                    .filter(|loot| {
                        Some(loot.item.production_key.as_str()) != entry.world_loot_exclusion
                    })
                    .cloned()
                    .collect();
            apply_gut_to_loot(&mut extra, 0);
            extended.entries.extend(extra);
        }
        let seed = loot_plan_seed(entry.facts.death);
        let count = |table| {
            row.loot_table_ref
                .as_ref()
                .and_then(|reference| plan_creature_loot(seed, reference, table).ok())
                .map_or(0, |plan| plan.entries.len())
                + entry.callback_loot.len()
                + entry.corpse_bonus_mint_count()
        };
        let (before, after) = (count(loot_table), count(&extended));
        let extra = after.saturating_sub(before);
        if check_inflight_loot_mint_capacity(0, after).is_err() {
            return true;
        }
        if extra > 0
            && (check_inflight_loot_mint_capacity(inflight_before, after).is_err()
                || !self
                    .admission
                    .states
                    .attack
                    .lock()
                    .await
                    .kills()
                    .reserve_extra_loot_mints(entry.facts.death, extra))
        {
            return false;
        }
        *loot_table = extended;
        true
    }
    /// The durable settle of one entry. Its future holds the principal's progression binding,
    /// whose policy carries the whole `CHARACTER_EXPERIENCE_TABLE_LEVELS` threshold table by
    /// value, across the reward writes, so [`KillSettle::settle`] keeps it on the heap: inline,
    /// it would grow every future that drains kills by several copies of that table.
    async fn settle_durably(
        &self,
        entry: &PendingKillSettlement,
        inflight_before: usize,
    ) -> Result<SettleReport, DurabilityError> {
        let admission = self.admission;
        if let Some(source) = entry.world_encounter
            && admission
                .root
                .credit_world_encounter_death(
                    admission.character,
                    admission.holder,
                    self.fence.item_fence(),
                    source,
                )
                .await
                .is_err()
        {
            return Ok(SettleReport {
                verdict: SettleVerdict::Retry,
                no_progression: false,
            });
        }
        if let Some(death) = &entry.seasonal_boss {
            let (scope, generation) = {
                let runtime = admission.runtime.lock().await;
                if runtime.owner_fence().is_err()
                    || runtime.binding().runtime_scope() != entry.facts.death.runtime_scope()
                    || runtime.binding().scope_generation()
                        != entry.facts.death.scope_ownership_generation()
                {
                    return Ok(SettleReport {
                        verdict: SettleVerdict::Retry,
                        no_progression: false,
                    });
                }
                (
                    runtime.binding().runtime_scope(),
                    runtime.binding().scope_generation(),
                )
            };
            if admission
                .root
                .credit_seasonal_boss(
                    admission.character,
                    admission.holder,
                    scope,
                    generation,
                    death.clone(),
                )
                .await
                .is_err()
            {
                return Ok(SettleReport {
                    verdict: SettleVerdict::Retry,
                    no_progression: false,
                });
            }
        }
        if entry.spider_death.is_some()
            || entry.world_change.is_some()
            || entry.mummy_death.is_some()
        {
            let current = {
                let runtime = admission.runtime.lock().await;
                let digest = runtime.content_pin().server_artifact_digest();
                let revision = format!(
                    "sha256:{}",
                    digest
                        .iter()
                        .map(|byte| format!("{byte:02x}"))
                        .collect::<String>()
                );
                (runtime.owner_fence().is_ok() && revision == entry.ground.content_revision).then(
                    || {
                        (
                            runtime.binding().runtime_scope(),
                            runtime.binding().scope_generation(),
                        )
                    },
                )
            };
            let Some((scope, generation)) = current else {
                return Ok(SettleReport {
                    verdict: SettleVerdict::Retry,
                    no_progression: false,
                });
            };
            if let Some(death) = entry.mummy_death
                && admission
                    .root
                    .record_mummy_death(
                        admission.character,
                        admission.holder,
                        scope,
                        generation,
                        death,
                    )
                    .await
                    .is_err()
            {
                return Ok(SettleReport {
                    verdict: SettleVerdict::Retry,
                    no_progression: false,
                });
            }
            if let Some(death) = entry.spider_death {
                admission
                    .root
                    .record_spider_nest_death(
                        admission.character,
                        admission.holder,
                        scope,
                        generation,
                        death,
                    )
                    .await?;
            }
            if let Some((epoch, event)) = &entry.world_change {
                match admission.root.credit_world_change_event(admission.character, admission.holder, scope, generation, *epoch, event.clone()).await {
                Ok(crate::durability::world_event::changes::counters::CreditOutcome::Applied { .. } |
                   crate::durability::world_event::changes::counters::CreditOutcome::AlreadyApplied) => {},
                Ok(crate::durability::world_event::changes::counters::CreditOutcome::Refused) => {
                    operator_event("world_change_credit_refused reason=stale_source_or_cycle");
                },
                Err(error) => return Err(error),
            }
            }
        }
        if entry.soulpit_experience.is_some() {
            return self.settle_soulpit(entry).await;
        }
        admission.credit_echo_warden_death(entry).await?;
        // W02 is a descendant of the committed native death independently of
        // personal rewards, ordinary corpse admission or the recipient's presence.
        self.admission.settle_activity_boss_defeat(entry).await?;
        if let Some(work) = &entry.death_outfit {
            let result = match admission
                .active_generation
                .and_then(|generation| generation.native_gameplay())
            {
                Some(native) => {
                    admission
                        .root
                        .grant_native_death_outfit(
                            admission.character,
                            admission.holder,
                            entry.facts.death,
                            work.outfit,
                            &work.recipients,
                            native,
                        )
                        .await
                }
                None => Err(crate::durability::DurabilityError::Unavailable),
            };
            if let Err(error) = result {
                operator_event(&format!("death_outfit_settle_deferred reason={error:?}"));
                return Ok(SettleReport {
                    verdict: SettleVerdict::Retry,
                    no_progression: false,
                });
            }
        }
        // Crystal grants BossStorage directly from the death's damage map. A missing
        // corpse reward row still has a canonical death and frozen quest recipients.
        if entry.row.is_none()
            && entry.encounter_experience.is_none()
            && (oteryn_gameplay_quests::quest::source_deaths::overlord(&entry.creature).is_some()
                || super::quest_kill_objectives::has_grave_boss_credit(entry))
        {
            let permit = admission.spell_lane_permit().await?;
            admission
                .settle_boss_without_experience(&permit, entry, true)
                .await
                .map_err(progression_failure)?;
        }
        let mut encounter_xp_settled = true;
        if let Some(experience) = entry.encounter_experience {
            let permit = admission.spell_lane_permit().await?;
            let mut captured = entry.clone();
            captured.encounter_experience =
                Some(self.modified_experience(entry, experience.get()).await?);
            match admission.settle_party_experience(&permit, &captured).await {
                Ok(party) => {
                    encounter_xp_settled = boss_xp_settled(&party.xp);
                    // Publish while the same Character revision slots and scope
                    // lane are held, so an activity handoff carries these marks.
                    admission
                        .states
                        .title_refresh
                        .mark(party.leveled.iter().copied());
                    admission.states.level_refresh.mark(party.leveled);
                    match party.xp {
                        Ok(xp) => admission
                            .states
                            .soul_kills
                            .mark(super::soul_kill_live::soul_hook(&xp)),
                        Err(CombatDeathRewardXpError::Progression(
                            CharacterProgressionError::Unavailable(error),
                        )) => return Err(error),
                        Err(_) => {}
                    }
                }
                Err(error) => {
                    operator_event(&format!("encounter_progression_deferred reason={error:?}"));
                    return Err(progression_failure(error));
                }
            }
        }
        // A real death may owe account awards even when no ordinary corpse
        // qualifies and the damage contributors have no payable experience.
        let awards_without_corpse = entry.row.is_none() && entry.has_boss_achievement_work();
        if awards_without_corpse {
            let permit = admission.spell_lane_permit().await?;
            admission
                .settle_boss_without_experience(&permit, entry, true)
                .await
                .map_err(progression_failure)?;
        }
        if let Some(boss) = &entry.bosstiary_only {
            let _permit = admission.spell_lane_permit().await?;
            let mut slot = admission
                .revision_sequencer
                .acquire(self.fence.character_id)
                .await;
            let session = DurabilitySession {
                root: admission.root,
                authority: admission.character,
                node: admission.holder,
            };
            let principal = RewardPrincipal {
                gameplay_fence: self.fence,
            };
            let result = crate::combat::settle_bosstiary(
                &session,
                &mut slot,
                &entry.facts,
                &principal,
                Some(boss),
            )
            .await;
            if let Err(CharacterProgressionError::Unavailable(error)) = result {
                return Err(error);
            }
            if matches!(result, Ok(true)) {
                admission.states.cyclopedia_tracker_refresh.mark(
                    self.fence.character_id,
                    TrackerKind::Bosstiary,
                    &boss.key,
                );
            }
            if let Err(ref error) = result {
                operator_event(&format!(
                    "kill_reward_bosstiary_failed creature={} reason={error:?}",
                    entry.creature
                ));
            }
            admission
                .credit_prey_kill(entry, None, &mut slot, self.fence)
                .await
                .map_err(progression_failure)?;
            admission.count_settled_kill(entry, &[]).await;
            let report = SettleReport {
                verdict: SettleVerdict::Final,
                no_progression: false,
            };
            return Ok(
                if awards_without_corpse || (result.is_ok() && encounter_xp_settled) {
                    record_settled_boss_rewards(entry, report)
                } else {
                    report
                },
            );
        }
        // Explicit native encounter XP and the Grizzly wrapper have settled.
        // A missing reward row admits no additional progression, Task Board,
        // equipment, proficiency or loot descendant.
        if entry.row.is_none() {
            if entry.prey_checkpoint.is_some() {
                let _permit = admission.spell_lane_permit().await?;
                let mut slot = admission
                    .revision_sequencer
                    .acquire(self.fence.character_id)
                    .await;
                admission
                    .credit_prey_kill(entry, None, &mut slot, self.fence)
                    .await
                    .map_err(progression_failure)?;
            }
            admission.count_settled_kill(entry, &[]).await;
            let report = SettleReport {
                verdict: SettleVerdict::Final,
                no_progression: false,
            };
            return Ok(if awards_without_corpse || encounter_xp_settled {
                record_settled_boss_rewards(entry, report)
            } else {
                report
            });
        }
        // SPELL-LOCK-2: qualify the party roster and equipment under the existing
        // lane before acquiring any Character revision slot.
        #[cfg(test)]
        if let Ok(barrier) = BEFORE_ORDINARY_KILL_LANE.try_with(Arc::clone) {
            barrier.0.notify_one();
            barrier.1.notified().await;
        }
        let from_memory = match self.experience_from_memory(entry).await? {
            FromMemory::No => None,
            FromMemory::Listed(party) => Some(party),
            FromMemory::Wait => {
                return Ok(SettleReport {
                    verdict: SettleVerdict::Retry,
                    no_progression: false,
                });
            }
        };
        let permit = admission.spell_lane_permit().await?;
        if entry.row.as_ref().is_some_and(|row| row.race.is_some()) {
            admission
                .freeze_task_board_recipients(&permit, entry)
                .await
                .map_err(progression_failure)?;
        }
        if !admission.prepare_boss_rewards(entry).await? {
            admission
                .states
                .attack
                .lock()
                .await
                .kills()
                .state()
                .refuse_source_drop(entry, SourceDropRefusalReason::InvalidBossRewardPlan);
            return Ok(SettleReport {
                verdict: SettleVerdict::Final,
                no_progression: false,
            });
        }
        let proficiency_only = admission
            .states
            .attack
            .lock()
            .await
            .kills()
            .state()
            .proficiency_deaths
            .iter()
            .any(|death| death.occurrence == entry.facts.occurrence && death.reward_principal_gone);
        if proficiency_only {
            admission
                .settle_boss_without_experience(&permit, entry, true)
                .await
                .map_err(progression_failure)?;
            drop(permit);
            if let Some(race) = entry.row.as_ref().and_then(|row| row.race.as_ref()) {
                admission
                    .credit_frozen_task_board_recipients(entry, race.key())
                    .await?;
            }
            admission.credit_weapon_proficiency_kill(entry).await;
            admission.count_settled_kill(entry, &[]).await;
            return Ok(record_settled_boss_rewards(
                entry,
                SettleReport {
                    verdict: SettleVerdict::Final,
                    no_progression: false,
                },
            ));
        }
        // A session without an XP binding keeps its existing no-write XP refusal.
        // Its admitted private rewards still use the same canonical death owner.
        if admission
            .progression_binding(self.fence.game_session_id)
            .is_none()
            && (entry.boss_reward_plan.get().is_some()
                || (entry.has_boss_achievement_work() && !entry.has_corpse()))
        {
            admission
                .settle_boss_without_experience(&permit, entry, false)
                .await
                .map_err(progression_failure)?;
        }
        if entry.talisman.get().is_none()
            && let Some(race) = entry.row.as_ref().and_then(|row| row.race.as_ref())
        {
            let Ok(occurrence) =
                crate::durability::bestiary_progress::BestiaryKillOccurrence::from_bytes(
                    entry.facts.occurrence,
                )
            else {
                return Ok(SettleReport {
                    verdict: SettleVerdict::Retry,
                    no_progression: false,
                });
            };
            // One drain reuses its admitted identity for several queued deaths. Earlier
            // descendants can advance the revision, so capture at the sequencer's current
            // cursor. Release this slot before acquiring the sorted party XP slots below.
            let mut slot = admission
                .revision_sequencer
                .acquire(self.fence.character_id)
                .await;
            let expected_character_revision = slot
                .cursor(admission.root, admission.character)
                .await
                .map_err(|error| match error {
                    CharacterAuthorityError::Unavailable(error) => error,
                    _ => DurabilityError::CommitRejected,
                })?;
            let fence = crate::durability::character_progression::CurrentCharacterGameplayFence {
                expected_character_revision,
                ..self.fence
            };
            let snapshot = admission
                .root
                .capture_bestiary_talisman(
                    admission.character,
                    admission.holder,
                    fence,
                    occurrence,
                    race,
                )
                .await
                .map_err(|error| match error {
                    BestiaryProgressError::Unavailable(error) => error,
                    _ => DurabilityError::CommitRejected,
                })?;
            let _ = entry.talisman.set(snapshot);
        }
        let mut entry = entry.clone();
        let event_rates = self.event_rates;
        let row = prepare_experience(admission, &mut entry, event_rates)
            .await
            .map_err(progression_failure)?;
        let party = if from_memory.is_some() {
            from_memory
        } else if admission
            .progression_binding(self.fence.game_session_id)
            .is_some()
        {
            match admission.settle_party_experience(&permit, &entry).await {
                Ok(party) => Some(party),
                Err(error) => {
                    operator_event(&format!("party_xp_settle_deferred reason={error:?}"));
                    // The corpse is the last writer for a boss achievement roster.
                    // A retryable XP failure must leave that writer uncommitted.
                    if matches!(
                        &error,
                        CharacterProgressionError::Unavailable(error)
                            if error.is_holder_unavailable() || entry.has_boss_achievement_work()
                    ) || entry.pending_boss_clock().is_some()
                        || super::quest_kill_objectives::has_grave_boss_credit(&entry)
                    {
                        return Err(progression_failure(error));
                    }
                    Some(super::party_kill_settlement::SettledPartyXp {
                        xp: Err(CombatDeathRewardXpError::Progression(error)),
                        slots: Vec::new(),
                        leveled: Vec::new(),
                        shared_loot: None,
                    })
                }
            }
        } else {
            None
        };
        let party_was_settled = party.is_some();
        let (party_xp, mut other_slots, mut leveled, shared_loot) = party
            .map_or((None, Vec::new(), Vec::new(), None), |p| {
                (Some(p.xp), p.slots, p.leveled, p.shared_loot)
            });
        let mut slot = if let Some(index) = other_slots
            .iter()
            .position(|s| s.character_id() == self.fence.character_id)
        {
            other_slots.remove(index)
        } else {
            admission
                .revision_sequencer
                .acquire(self.fence.character_id)
                .await
        };
        let expected_character_revision = slot
            .cursor(admission.root, admission.character)
            .await
            .map_err(|error| match error {
                CharacterAuthorityError::Unavailable(error) => error,
                _ => DurabilityError::CommitRejected,
            })?;
        let fence = crate::durability::character_progression::CurrentCharacterGameplayFence {
            expected_character_revision,
            ..self.fence
        };
        let bestiary = CreatureDeathBestiaryInput {
            race: row.race.clone(),
            corpse_source: if REWARDS.quest_remains.contains(&entry.creature)
                || matches!(
                    entry.creature.as_str(),
                    oteryn_gameplay_quests::quest::make_believe::CULT_INITIATE
                        | oteryn_gameplay_quests::quest::make_believe::MOONSILVER_CUSTODIAN
                )
                || (row.race.is_none()
                    && oteryn_gameplay_quests::quest::reward_callbacks::reads_corpse_of(
                        &entry.creature,
                    )) {
                // Quest USE qualifies these remains through their original Creature identity.
                admission.active_generation.and_then(|generation| {
                    generation
                        .native_gameplay()?
                        .creature_profiles()
                        .records
                        .iter()
                        .map(|record| &record.profile.target)
                        .find(|target| target.key == entry.creature)
                        .map(|target| crate::durability::item_mint::TypedDefinitionRef {
                            family: "Creature".into(),
                            production_key: target.key.clone(),
                            revision_ref: target.revision.clone(),
                        })
                })
            } else {
                None
            },
            boss: row.boss.clone(),
            talisman: entry.talisman.get().cloned(),
            listed: entry.lists_bestiary(),
        };
        let listed_corpse = self.listed_corpse(&entry, &row, &bestiary);
        let corpse_facts = if entry.prepared_loot.get().is_some() {
            None
        } else {
            match self.corpse_route(&entry, listed_corpse).await? {
                CorpseRoute::Commit => None,
                CorpseRoute::List(facts) => Some(facts),
                CorpseRoute::Wait => {
                    return Ok(SettleReport {
                        verdict: SettleVerdict::Retry,
                        no_progression: false,
                    });
                }
            }
        };
        let (loot_table, tutorial_corruptor) = if let Some(saved) = entry.prepared_loot.get() {
            let tutorial = match saved.tutorial.clone() {
                Some(claim) => Some(
                    claim
                        .with_current_fence(fence)
                        .ok_or(DurabilityError::CommitRejected)?,
                ),
                None => None,
            };
            (saved.table.clone(), tutorial)
        } else {
            let retained_corpse_bonus = entry
                .corpse_bonus_loot
                .as_ref()
                .and_then(|bonus| bonus.prepared.get());
            let loot_table = if let Some(retained) = retained_corpse_bonus {
                retained.clone()
            } else {
                let mut loot_table = row.loot_table.clone();
                if let Some(race) = &row.race {
                    let bonus = entry
                        .talisman
                        .get()
                        .map_or(0, |snapshot| snapshot.bonuses(race.key())[2]);
                    apply_talisman_loot_bonus(&mut loot_table, bonus);
                }
                if entry.boss_reward.is_none() {
                    let bonus = entry
                        .boss_slot_bonuses
                        .get()
                        .and_then(|v| {
                            v.iter()
                                .find(|(c, _)| c == entry.facts.principal.character.as_bytes())
                        })
                        .map_or(0, |(_, b)| *b);
                    super::boss_encounter::apply_slot_loot_bonus(
                        &mut loot_table,
                        bonus,
                        entry.facts.occurrence,
                        |key| admission.reward_table().is_daily_boss_equipment(key),
                    );
                }
                // The captured reward principal is Global's highest-damage loot owner. Read its live
                // session value only after the current fence has been requalified; party members' stamina
                // affects their XP, not ownership of this corpse's loot.
                let live_stamina = admission
                    .states
                    .spell_states
                    .lock()
                    .await
                    .live_stamina(entry.facts.principal.actor, entry.facts.principal.session);
                let robbery_bag = entry.facts.bank_robbery.and_then(|_| {
                    loot_table
                        .entries
                        .iter()
                        .find(|loot| {
                            loot.item.production_key
                                == crate::durability::world_event::bank_robbery::BAG
                        })
                        .cloned()
                });
                use crate::durability::world_event::vintage;
                if row.corpse_item.is_some()
                    && vintage::berry_drop_creature(&entry.creature)
                    && admission
                        .root
                        .vintage_berry_season(admission.world_id, admission.reset_epoch)
                        .await
                        .unwrap_or(false)
                    && let Some(item) = admission
                        .reward_table()
                        .admitted_source_item(REWARDS.berry_item)
                {
                    loot_table.entries.push(crate::combat::LootTableEntry {
                        item: item.clone(),
                        min_count: REWARDS.berry_count,
                        max_count: REWARDS.berry_count,
                        probability_ppm: Some(vintage::BERRY_DROP_PPM),
                        details: Default::default(),
                    });
                }
                apply_hunting_stamina_to_loot(&mut loot_table, live_stamina);
                let receives_loot = live_stamina
                    .is_none_or(oteryn_gameplay_characters::stamina::hunting_loot_allowed);
                let mut duplex = false;
                if loot_table.entries.is_empty()
                    && let Some(bag) = &robbery_bag
                {
                    loot_table.entries.push(bag.clone());
                }
                // SV09: two full rolls for Double Loot; Reward System loot is excluded.
                if entry.boss_reward.is_none() {
                    apply_scheduled_loot_rate(
                        &mut loot_table,
                        self.event_rates.loot,
                        &entry.creature,
                    );
                }
                if !loot_table.entries.is_empty() {
                    #[cfg(test)]
                    if let Ok(barrier) = FORGE_LOOT_CHECKOUT.try_with(Arc::clone) {
                        barrier.0.notify_one();
                        barrier.1.notified().await;
                    }
                    // A busy holder fails fast here: this settle holds the Channel
                    // spell lane, so the kill is requeued and retried by the next drain.
                    let active = match &corpse_facts {
                        Some(facts) => facts.wealth_duplex,
                        None => admission
                            .root
                            .wealth_duplex_active(admission.character, self.fence.character_id)
                            .await
                            .map_err(|error| match error {
                                ItemUseError::Unavailable(error) => error,
                                _ => DurabilityError::CommitRejected,
                            })?,
                    };
                    let single = loot_table.entries.len();
                    if active
                        && let Ok(base) = admission.reward_table().row(&entry.creature)
                        && !self
                            .wealth_duplex(&entry, &row, &base, &mut loot_table, inflight_before)
                            .await
                    {
                        return Ok(SettleReport {
                            verdict: SettleVerdict::Retry,
                            no_progression: false,
                        });
                    }
                    duplex = loot_table.entries.len() > single;
                }
                entry.loot_words.settle(receives_loot, duplex);
                if let Some(bag) = robbery_bag {
                    // The recovery item remains guaranteed under ordinary loot-rate
                    // modifiers. Full additional rolls retain their distinct causes.
                    let bag_key = &bag.item.production_key;
                    for loot in loot_table
                        .entries
                        .iter_mut()
                        .filter(|loot| &loot.item.production_key == bag_key)
                    {
                        loot.probability_ppm = bag.probability_ppm;
                        loot.details.rated_probability_ppm = None;
                    }
                }
                if row.corpse_item.is_some() {
                    super::quest_death_loot::append(&mut loot_table, &entry);
                }
                if row.corpse_item.is_some()
                    && let Some(bonus) = &entry.corpse_bonus_loot
                {
                    loot_table.entries.extend(bonus.sliver.iter().cloned());
                    if let Some(reference) = row.loot_table_ref.as_ref() {
                        super::gem_atelier_drops::append_corpse_gems(
                            &mut loot_table,
                            loot_plan_seed(entry.facts.death),
                            reference,
                            &bonus.gems,
                        );
                    }
                    let _ = bonus.prepared.set(loot_table.clone());
                }
                loot_table
            };
            // Ordinary stamina/event/duplex transforms must never remove or multiply
            // the one-shot tutorial reward. Its arm is consumed by the atomic MINT.
            let (loot_table, tutorial_corruptor) = admission
                .tutorial_corruptor_table(fence, &entry, loot_table)
                .await?;

            let _ = entry.prepared_loot.set(PreparedKillLoot {
                table: loot_table.clone(),
                tutorial: tutorial_corruptor.clone(),
            });
            (loot_table, tutorial_corruptor)
        };
        // The cached first table can contain more ordinary rolls than this
        // retry's live modifiers reserved. Charge only its positive shortfall;
        // the existing take and extras are both released on every requeue/end.
        if let Some(reference) = row.loot_table_ref.as_ref()
            && let Ok(plan) =
                plan_creature_loot(loot_plan_seed(entry.facts.death), reference, &loot_table)
            && !admission
                .states
                .attack
                .lock()
                .await
                .kills()
                .ensure_loot_mint_reservation(
                    entry.facts.death,
                    self.initial_loot_mints,
                    plan.entries.len(),
                )
        {
            return Ok(SettleReport {
                verdict: SettleVerdict::Retry,
                no_progression: false,
            });
        }
        let recorded = self
            .record_corpse(
                &entry,
                corpse_facts.and_then(|facts| facts.room),
                listed_corpse.filter(|_| party_was_settled && tutorial_corruptor.is_none()),
                row.loot_table_ref
                    .as_ref()
                    .map(|reference| (reference, &loot_table)),
                inflight_before,
            )
            .await;
        let was_recorded = recorded.is_some();
        if was_recorded
            && !leveled.is_empty()
            && let Some(journal) = admission.states.journal.get()
        {
            journal.save_early();
        }
        let input = CreatureDeathRewardInput::<CHARACTER_EXPERIENCE_TABLE_LEVELS> {
            recorded,
            tutorial_corruptor,
            atomic_source_loot: entry
                .source_callback_loot
                .as_ref()
                .is_some_and(|source| source.selected_item().is_some()),
            boss_achievement: entry
                .boss_achievements
                .as_ref()
                .filter(|_| party_xp.as_ref().is_none_or(boss_xp_settled))
                .map(|achievement| achievement.work.clone()),
            corpse_item: row.corpse_item.clone(),
            loot_table_ref: row.loot_table_ref.clone(),
            loot_table,
            ground: entry.ground.clone(),
            inflight_loot_mints_before_this_death: inflight_before,
            reward_principals: vec![RewardPrincipal {
                gameplay_fence: fence,
            }],
            xp_amount: row.xp_amount,
            // ARCH-PROGRESSION-SOURCE-0 §1.4: the principal's own session binding; an unbound
            // session settles corpse and loot only (`no_progression_binding`).
            progression: admission
                .progression_binding(self.fence.game_session_id)
                .map(|binding| (*binding).clone()),
        };
        let session = DurabilitySession {
            root: admission.root,
            authority: admission.character,
            node: admission.holder,
        };
        let mut outcome = if let Some(xp) = party_xp {
            settle_creature_death_rewards_with_party_experience(
                &permit,
                entry.facts,
                &session,
                &mut slot,
                input,
                bestiary,
                xp,
            )
            .await
        } else {
            settle_creature_death_rewards_with_bestiary(
                &permit,
                entry.facts,
                &session,
                &mut slot,
                input,
                bestiary,
            )
            .await
        };
        let loot_source_generation = admission
            .states
            .server_messages
            .loot_generation(entry.facts.principal.session);
        let mut party_loot = Vec::new();
        if let Ok(outcome) = &outcome {
            if entry.ground.boss_spawn.is_some() && matches!(outcome.rewards.loot, Ok(Some(_))) {
                let _ = entry.boss_clock_settled.set(());
            }
            party_loot = admission
                .analyser_loot(
                    &entry,
                    party_was_settled && xp_retryable(&outcome.rewards.xp),
                    matches!(outcome.rewards.loot, Ok(Some(_))),
                    &outcome.rewards.committed_loot,
                )
                .await;
            admission
                .count_settled_kill(&entry, &outcome.rewards.committed_loot)
                .await;
            if !party_was_settled && let Ok(xp) = &outcome.rewards.xp {
                let award = match xp {
                    crate::durability::character_progression::ExperienceCommitOutcome::Committed(award)
                    | crate::durability::character_progression::ExperienceCommitOutcome::AlreadyCommitted(award) => award,
                };
                let receipts = admission.analyser_receipts(entry.target).await;
                if let Ok(mut receipts) = receipts.lock()
                    && receipts.xp.insert(award.character_id)
                {
                    admission.states.analyser.push(
                        entry.facts.principal.actor,
                        entry.facts.principal.session,
                        oteryn_protocol_oteryn::analyser::AnalyserFact::Experience {
                            raw: u64::try_from(row.xp_amount.get()).unwrap_or(0),
                            gained: u64::try_from(award.experience_awarded.get()).unwrap_or(0),
                        },
                    );
                }
            }
        }
        // Publish every committed recipient effect while its revision slots
        // and the source lane are still held. An activity handoff takes these
        // same guards, so it cannot move the Character between award and mark.
        if let Ok(outcome) = &outcome
            && let Ok(xp) = &outcome.rewards.xp
        {
            leveled.extend(super::level_up_live::leveled_character(xp));
        }
        // P12a: completed Bestiary entries can unlock Beastly or a class title even when
        // the race has no individual kill-count title (PR #2782 Q2).
        // A kill in the list marks them after its save (`list_saver.rs`).
        let titled = row.race.as_ref().is_some_and(|race| {
            !entry.lists_bestiary()
                && oteryn_protocol_oteryn::character_info::TRACKED_CREATURES.contains(&race.key())
        }) || row.boss.is_some()
            || outcome.as_ref().is_ok_and(|settled| {
                matches!(&settled.bestiary, Ok(CombatBestiaryOutcome::Recorded(kill))
                    if bestiary_completion_affects_titles(kill))
            });
        admission.states.title_refresh.mark(
            leveled
                .iter()
                .copied()
                .chain(titled.then_some(fence.character_id)),
        );
        admission.states.level_refresh.mark(leveled);
        if let Ok(outcome) = &outcome
            && let Ok(xp) = &outcome.rewards.xp
        {
            admission
                .states
                .soul_kills
                .mark(super::soul_kill_live::soul_hook(xp));
        }
        // P22d: a committed Bestiary or Bosstiary kill refreshes the tracker it is on.
        if let Ok(outcome) = &outcome {
            let marks = &admission.states.cyclopedia_tracker_refresh;
            if let Ok(CombatBestiaryOutcome::Recorded(BestiaryKillOutcome::Committed(kill))) =
                &outcome.bestiary
            {
                marks.mark(kill.character_id, TrackerKind::Bestiary, &kill.race_key);
            }
            if matches!(outcome.bosstiary, Ok(true))
                && let Some(boss) = &row.boss
            {
                marks.mark(self.fence.character_id, TrackerKind::Bosstiary, &boss.key);
            }
        }
        let mut report = classify(&entry.creature, &mut outcome);
        // PREY-DIFF (2026-11-01): keep the kill queued until its idempotent
        // measurement is committed against this exact live selection.
        if report
            .as_ref()
            .is_ok_and(|settled| settled.verdict == SettleVerdict::Final)
            && let Ok(committed) = &outcome
            && let Err(error) = admission
                .credit_prey_kill(&entry, Some(&committed.rewards.loot), &mut slot, fence)
                .await
        {
            report = Err(progression_failure(error));
        }
        // No leaf notification lock survives this point. Release revisions and
        // lane before descendants that take the native runtime or reenter a lane.
        drop(slot);
        drop(other_slots);
        drop(permit);
        admission
            .party_loot_notice(
                &entry,
                &party_loot,
                loot_source_generation,
                shared_loot.as_ref(),
            )
            .await;
        // Never complete the bounty while this death's Bestiary/loot receipt is unresolved.
        // Crystal creature.cpp:536-590 credits every contributor and enabled shared-XP party.
        if report
            .as_ref()
            .is_ok_and(|settled| settled.verdict == SettleVerdict::Final)
            && outcome.is_ok()
            && let Some(race) = &row.race
            && let Err(error) = admission
                .credit_frozen_task_board_recipients(&entry, race.key())
                .await
        {
            report = Err(error);
        }
        if outcome.is_ok() {
            admission.credit_weapon_proficiency_kill(&entry).await;
        }
        // Crystal boss_lever_death.lua:21-32 keeps the physical corpse in the room.
        // Refresh ordinary Ground views for both first commits and retained/replayed
        // corpse receipts, including a resumed settle after commit cancellation. A corpse in the
        // list changes no stored row yet, and its save asks for the refresh.
        if !was_recorded
            && let Ok(outcome) = &outcome
            && matches!(
                outcome.rewards.loot,
                Ok(_) | Err(CombatDeathRewardLootError::Mint(_, _))
            )
        {
            admission.states.loop_ground.invalidate();
        }
        let source_plain_body = self.is_plain_body(entry.row.as_deref());
        let mut runtime = admission.runtime.lock().await;
        if !source_plain_body
            && let Ok(outcome) = &outcome
            && let CorpseBind::Refused(error) =
                bind_settled_corpse(&mut runtime, &entry, &outcome.rewards.loot)
        {
            operator_event(&format!(
                "kill_reward_corpse_unbound creature={} reason={error:?}",
                entry.creature
            ));
            // The committed MINT is replayable after transient projection allocation failure.
            if matches!(error, CarrierError::AllocationFailed) {
                return report.map(|mut report| {
                    report.verdict = SettleVerdict::Retry;
                    report
                });
            }
        }
        if source_plain_body && outcome.is_ok() {
            admission.states.loop_ground.invalidate();
        }
        if outcome.as_ref().is_ok_and(|outcome| {
            outcome.rewards.loot.is_ok() && boss_xp_settled(&outcome.rewards.xp)
        }) {
            report.map(|report| record_settled_boss_rewards(&entry, report))
        } else {
            report
        }
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    async fn credit_frozen_task_board_recipients(
        &self,
        entry: &PendingKillSettlement,
        race: &str,
    ) -> Result<(), DurabilityError> {
        let Some(recipients) = entry.task_board_recipients.get() else {
            return Err(DurabilityError::CommitRejected);
        };
        for recipient in recipients {
            if recipient.unwanted {
                self.restore_quest_copy(recipient.fence.game_session_id)
                    .await;
                continue;
            }
            let Some(current) = self
                .current_quest_fence_durable(recipient.fence.game_session_id)
                .await?
            else {
                // D52: never move an original grant to a replacement physical session.
                continue;
            };
            if current.character_id != recipient.fence.character_id
                || current.character_lease_generation != recipient.fence.character_lease_generation
                || current.runtime_scope != recipient.fence.runtime_scope
                || current.scope_ownership_generation != recipient.fence.scope_ownership_generation
            {
                continue;
            }
            self.credit_task_board_kill_durable(current, race, recipient.occurrence)
                .await
                .map_err(progression_failure)?;
        }
        Ok(())
    }

    async fn credit_weapon_proficiency_kill(&self, entry: &PendingKillSettlement) {
        self.credit_weapon_proficiency_points(entry, proficiency_points(self, entry))
            .await;
    }

    async fn credit_weapon_proficiency_points(
        &self,
        entry: &PendingKillSettlement,
        points: Option<u32>,
    ) {
        let contributors = self
            .states
            .attack
            .lock()
            .await
            .kills()
            .state()
            .proficiency_deaths
            .iter()
            .find(|death| death.occurrence == entry.facts.occurrence)
            .map(|death| death.contributors.clone())
            .unwrap_or_default();
        let mut checkpoints = Vec::new();
        {
            let runtime = self.runtime.lock().await;
            if runtime.owner_fence().is_err() {
                return;
            }
            let Ok(mut sessions) = self.states.proficiencies.lock() else {
                return;
            };
            for contributor in &contributors {
                // A transition fence blocks new attacks, not the acknowledgement of death
                // facts frozen under the contributor's bound lease. The exact actor/session
                // must still exist; the checkpoint independently resolves current DB fences.
                let in_channel = runtime
                    .player_control_facts(contributor.actor, contributor.session)
                    .is_ok();
                let Some(owner) = sessions.get_mut(&contributor.session) else {
                    continue;
                };
                use sha2::{Digest, Sha256};
                let roll = Sha256::new()
                    .chain_update(b"oteryn:daily-proficiency:v2\0")
                    .chain_update(entry.facts.occurrence)
                    .chain_update(contributor.session.as_bytes())
                    .finalize();
                let roll = u16::from_be_bytes([roll[0], roll[1]]) % 100;
                let streak = self
                    .states
                    .resting_areas
                    .streak(contributor.session, contributor.actor)
                    .unwrap_or(0);
                let points = daily_proficiency_points(points, streak, roll as u8);
                if credit_proficiency(
                    owner,
                    entry.facts.occurrence,
                    entry.facts.death_at_ms,
                    points,
                    in_channel,
                    contributor.last_damage_at_ms,
                    &contributor.weapon,
                )
                .is_some()
                    && owner.checkpoint_due(self.owner_now().get(), false)
                {
                    checkpoints.push((contributor.actor, contributor.session));
                }
            }
        }
        for (actor, session) in checkpoints {
            let _ = self.save_weapon_proficiency(actor, session, false).await;
        }
    }
}

/// The death/session binding makes retrying a kill unable to reroll the bonus.
fn daily_proficiency_points(points: Option<u32>, streak: u32, roll: u8) -> Option<u32> {
    let points = points?;
    if roll < oteryn_gameplay_progression::daily_reward::proficiency_bonus_chance(streak) {
        points.checked_mul(2)
    } else {
        Some(points)
    }
}

fn proficiency_points(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    entry: &PendingKillSettlement,
) -> Option<u32> {
    if entry.soulpit_experience.is_some() {
        return Some(1500);
    }
    use crate::domain::weapon_proficiency::{
        BossCategory, CreatureDifficulty, CreatureInfluence, boss_points, creature_points,
    };
    let native = admission.active_generation?.native_gameplay()?;
    let profile = native
        .creature_profiles()
        .records
        .iter()
        .find(|row| row.profile.target.key == entry.creature)?;
    let oteryn_gameplay_content::content::ProjectV2AuthoringProfileData::Creature(creature) =
        &profile.profile.data
    else {
        return None;
    };
    if let Some(boss) = &creature.bosstiary {
        return Some(boss_points(match boss.category.as_str() {
            "bane" => BossCategory::Bane,
            "archfoe" => BossCategory::Archfoe,
            "nemesis" => BossCategory::Nemesis,
            _ => return None,
        }));
    }
    let difficulty = match creature.bestiary.as_ref()?.difficulty.as_str() {
        "harmless" => CreatureDifficulty::Harmless,
        "trivial" => CreatureDifficulty::Trivial,
        "easy" => CreatureDifficulty::Easy,
        "medium" => CreatureDifficulty::Medium,
        "hard" => CreatureDifficulty::Hard,
        "challenging" => CreatureDifficulty::Challenging,
        _ => return None,
    };
    let influence = match entry.forge.as_ref().map(|forge| forge.kind) {
        Some(crate::domain::forge_creature::ForgeCreature::Fiendish) => CreatureInfluence::Fiendish,
        Some(crate::domain::forge_creature::ForgeCreature::Influenced(stacks)) => {
            CreatureInfluence::Stacks(stacks)
        }
        None => CreatureInfluence::Stacks(0),
    };
    creature_points(difficulty, influence).ok()
}

#[allow(
    clippy::too_many_arguments,
    reason = "the frozen death and contributor facts are independently validated"
)]
fn credit_proficiency(
    owner: &mut super::weapon_proficiency::WeaponProficiencyDispatch,
    occurrence: [u8; 16],
    death_at_ms: u64,
    points: Option<u32>,
    in_channel: bool,
    last_damage_at_ms: u64,
    weapon: &str,
) -> Option<u32> {
    owner.dispatch_kill(super::weapon_proficiency::KillDispatch {
        death_occurrence: occurrence,
        death_at_ms,
        creature_is_summon: false,
        points,
        contributor: crate::domain::weapon_proficiency::ProficiencyKillContributor {
            character_in_channel: in_channel,
            last_damage_at_ms,
            equipped_weapon_item_key: Some(weapon),
            weapon_has_promoted_proficiency: true,
        },
    })
}

/// Crystal player.cpp:6584-6607,12932-12936: only the non-summon stack-40 kill
/// awards 1500 weapon points. It uses this existing proficiency owner and its normal
/// contributor window, current equipment, daily bonus, duplicate and checkpoint rules.
pub(super) fn credit_soulpit_weapon_proficiency(
    owner: &mut super::weapon_proficiency::WeaponProficiencyDispatch,
    reward: &super::soulpit::runtime::SoulpitBossReward,
    session: GameSessionId,
    contributor: crate::domain::weapon_proficiency::ProficiencyKillContributor<'_>,
    daily_streak: u32,
) -> Option<u32> {
    if reward.death.tag.stack != crate::domain::soulpit::SoulpitStack::Boss
        || reward.death.tag.is_summon
        || !reward.death.damage_shares.iter().any(|share| {
            share.session == Some(session)
                && share.total > 0
                && share.last_damage_at_ms == Some(contributor.last_damage_at_ms)
        })
    {
        return None;
    }
    use sha2::{Digest, Sha256};
    let roll = Sha256::new()
        .chain_update(b"oteryn:daily-proficiency:v2\0")
        .chain_update(reward.occurrence)
        .chain_update(session.as_bytes())
        .finalize();
    let roll = (u16::from_be_bytes([roll[0], roll[1]]) % 100) as u8;
    owner.dispatch_kill(super::weapon_proficiency::KillDispatch {
        death_occurrence: reward.occurrence,
        death_at_ms: reward.death_at_ms,
        creature_is_summon: false,
        points: daily_proficiency_points(Some(1500), daily_streak, roll),
        contributor,
    })
}

#[cfg(test)]
impl KillSettlementQueue {
    /// The queued deaths have no reward row, as a creature whose rewards the content leaves out.
    pub(super) fn without_reward_rows(&self) {
        for entry in &mut self.state().queued {
            entry.soulpit_experience = None;
            entry.row = None;
        }
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "kill_reward/soulpit_tests.rs"]
mod soulpit_proficiency_tests;

/// Spoils increases every independent loot chance by its hundredths-of-percent bonus. The
/// multiplication rounds up, matching Global's combat bonus rounding, and guaranteed drops cap
/// at the planner's one-million ppm scale.
fn apply_gut_to_loot(entries: &mut [crate::combat::LootTableEntry], gut_bonus_hundredths: u32) {
    for entry in entries {
        if entry.details.creature_product {
            entry.details.gut_bonus_hundredths = gut_bonus_hundredths;
        }
        apply_gut_to_loot(&mut entry.details.children, gut_bonus_hundredths);
    }
}

/// Gives the Gut Charm to the first `base_entries` of `table`: what follows them are further
/// rolls of the same monster.
fn apply_gut_to_base_roll(
    table: &mut oteryn_gameplay_items::loot_plan::LootTableDefinition,
    base_entries: usize,
    gut_bonus_hundredths: u32,
) {
    let base = base_entries.min(table.entries.len());
    apply_gut_to_loot(&mut table.entries[..base], gut_bonus_hundredths);
}

fn apply_talisman_loot_bonus(
    table: &mut oteryn_gameplay_items::loot_plan::LootTableDefinition,
    bonus_hundredths: i64,
) {
    let Ok(bonus) = u64::try_from(bonus_hundredths) else {
        return;
    };
    if bonus == 0 {
        return;
    }
    for entry in &mut table.entries {
        if let Some(chance) = entry.probability_ppm {
            let scaled = u64::from(chance)
                .saturating_mul(10_000_u64.saturating_add(bonus))
                .saturating_add(9_999)
                / 10_000;
            entry.probability_ppm = Some(u32::try_from(scaled.min(1_000_000)).unwrap_or(1_000_000));
        }
    }
}
#[cfg(test)]
#[path = "kill_reward_tests.rs"]
mod tests;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod party_loot_tests {
    use super::*;
    use crate::combat::LootDefinitionRef;
    use crate::content::item_ref::ItemDefinitionIndex;
    use crate::domain::currency::Coin;
    use crate::foundation::{CharacterId, CharacterLease, MovementLocalPosition};
    use crate::gameplay_transport::{
        actor_spell::tests::runtime_with_capacity,
        analyser::{AnalyserStreams, DeathReceipts, race},
    };
    use oteryn_gameplay_entities::{PartyMemberSnapshot, PartyPresence, PartySnapshot};
    use oteryn_protocol_oteryn::analyser::{
        AnalyserFact, AnalyserItemCount, decode_analyser_facts,
    };
    use std::num::NonZeroU16;

    #[test]
    fn party_kill_loot_notice_reaches_members() {
        check_party_kill_loot(false, true);
    }

    #[test]
    fn party_kill_loot_does_not_change_a_peers_personal_totals() {
        check_party_kill_loot(true, true);
    }

    #[test]
    fn solo_kill_loot_notice_reaches_only_the_owner() {
        check_party_kill_loot(false, false);
    }

    #[allow(
        clippy::expect_used,
        reason = "fixture and wire assertions name the failed step"
    )]
    fn check_party_kill_loot(accounting: bool, in_party: bool) {
        use crate::gameplay_transport::raid_notices::ServerMessageHub;
        use oteryn_protocol_oteryn::zones_nologout::ServerMessage;
        let messages = ServerMessageHub::default();
        let tags = [31, 32, 33, 34];
        let (mut runtime, principal_actor, principal_session) =
            runtime_with_capacity(tags[0], tags.len());
        let id = |tag| [0, 0, 0, 0, 0, tag, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, tag];
        let streams = AnalyserStreams::default();
        let players = tags.map(|tag| {
            let (actor, session) = if tag == tags[0] {
                (principal_actor, principal_session)
            } else {
                let session = GameSessionId::decode(&id(tag)).expect("session");
                let reservation = runtime.reserve_fresh_session(session).expect("reserve");
                (
                    runtime.commit_fresh_session(reservation).expect("actor"),
                    session,
                )
            };
            let character = CharacterId::decode(&id(tag)).expect("character");
            runtime
                .bind_attacker_lease(
                    actor,
                    session,
                    CharacterLease::new(character, 1).expect("lease"),
                )
                .expect("bind");
            runtime
                .initialize_pinned_test_position(
                    actor,
                    MovementLocalPosition {
                        x: 100,
                        y: 100,
                        floor: 7,
                    },
                )
                .expect("position");
            assert_eq!(streams.snapshot(actor, session, 1, None), Some(false));
            assert!(messages.join(session, 1));
            (actor, session, character)
        });
        let [(actor, session, character), member, other_member, outsider] = players;
        let party = PartySnapshot {
            world: *runtime.binding().world_id().as_bytes(),
            character: *character.as_bytes(),
            party_id: Some(id(35)),
            revision: Some(1),
            leader: Some(*character.as_bytes()),
            shared_xp_enabled: false,
            members: [character, member.2, other_member.2]
                .into_iter()
                .zip(1..)
                .map(|(character, invitation_order)| PartyMemberSnapshot {
                    character: *character.as_bytes(),
                    invitation_order,
                    presence_revision: 1,
                    presence: PartyPresence::Channel,
                    channel: runtime
                        .binding()
                        .channel_id()
                        .map(|channel| *channel.as_bytes()),
                })
                .collect(),
            observed_database_micros: 1,
        };
        assert!(party.is_well_formed());
        let index = ItemDefinitionIndex::decode(include_bytes!(
            "../../../../../tools/content-schema/native-gameplay/item-keys.json"
        ))
        .expect("item index");
        let coin = Coin::Gold;
        let key = coin.production_key();
        let revision = index.revision(key).expect("coin revision");
        let definition = LootDefinitionRef::new("Item", key, revision);
        let committed = [(
            crate::durability::item_mint::CommittedItemMint {
                transaction_id: id(36),
                event_id: id(37),
                item_instance_id: id(38),
                occurred_at_unix_ms: 1,
                envelope_sha256: [31; 32],
            },
            definition,
            1,
        )];
        let principal = CapturedRewardPrincipal {
            character,
            lease_generation: 1,
            session,
            actor,
        };
        let receipts = Mutex::new(DeathReceipts::default());
        let creature = "oteryn:creature.rat";
        let publish = || {
            streams.publish_kill_loot(
                &runtime,
                &receipts,
                &index,
                (&principal, creature),
                Some((
                    &messages,
                    in_party.then_some(&party),
                    None,
                    "active prey bonus",
                )),
                &committed,
            )
        };
        let expected = vec![AnalyserFact::KillLoot {
            race: race(creature),
            corpse_items: vec![AnalyserItemCount {
                item_type: index
                    .definition_ref("Item", key, revision)
                    .expect("coin type"),
                count: NonZeroU16::MIN,
            }],
            gold: coin.worth(),
        }];

        if accounting {
            // The peer has its own loot awaiting delivery when the party member kills.
            streams.push(member.0, member.1, expected[0].clone());
        }
        publish();
        let bytes = streams
            .next(actor, session, 1)
            .expect("owner's committed loot");
        assert_eq!(
            decode_analyser_facts(&bytes).expect("kill loot fact"),
            expected
        );
        if accounting {
            let bytes = streams
                .next(member.0, member.1, 1)
                .expect("peer's own loot");
            assert_eq!(
                decode_analyser_facts(&bytes).expect("peer's loot facts"),
                expected
            );
        }
        for (actor, session, _) in [member, other_member] {
            assert!(streams.next(actor, session, 1).is_none());
        }
        let notified = if in_party {
            vec![players[0], member, other_member]
        } else {
            vec![players[0]]
        };
        for (_, session, _) in [players[0], member, other_member] {
            let expected = notified.iter().any(|player| player.1 == session).then(|| {
                ServerMessage::StatusText(format!(
                    "Loot of {creature}: a gold coin (active prey bonus)."
                ))
            });
            assert_eq!(messages.take(session, 1), expected);
        }
        assert!(streams.next(outsider.0, outsider.1, 1).is_none());
        assert!(messages.take(outsider.1, 1).is_none());
        publish();
        for (actor, session, _) in players {
            assert!(streams.next(actor, session, 1).is_none(), "replayed mint");
            assert!(messages.take(session, 1).is_none(), "replayed loot notice");
        }
    }
}

#[cfg(test)]
#[test]
fn native_death_outfit_binds_magma_bubble_to_the_existing_base() {
    use oteryn_gameplay_quests::quest::reward_callbacks::OutfitReward;

    assert_eq!(death_outfit_key("oteryn:boss.magma_bubble"), None);
    assert_eq!(death_outfit_key("oteryn:creature.the_primal_menace"), None);
    let reward = death_outfit_key("oteryn:creature.magma_bubble").map(|outfit| OutfitReward {
        outfit: outfit.into(),
        addons: 0,
        sex: None,
    });
    assert_eq!(
        reward.map(|reward| reward.grant_key(0)).as_deref(),
        Some("oteryn:outfit.fire_fighter/quest-grant/0")
    );
}

#[cfg(test)]
tokio::task_local! {
    pub(super) static BEFORE_ORDINARY_KILL_LANE:
        Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
}
