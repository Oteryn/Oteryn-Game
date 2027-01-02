//! Core part of `gameplay_transport::kill_reward`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::content::creature_reward::CreatureRewardTable;
use crate::durability::DurabilityError;
use crate::durability::character_progression::CharacterProgressionError;
use crate::gameplay_transport::creature_death::DeathScene;
use oteryn_gameplay_encounters::bosses::rotten_blood::bakragore_think::BAKRAGORE_KEY;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeathRewards {
    pub tutorial: String,
    pub tutorial_mints: usize,
    pub portal_roll: [u32; 2],
    pub library_roster: Vec<String>,
    pub outfit_grant: [String; 2],
    pub quest_remains: Vec<String>,
    pub berry_item: u32,
    pub berry_count: u32,
}

// A malformed embedded record is a build defect.
#[allow(clippy::expect_used)]
pub static REWARDS: std::sync::LazyLock<DeathRewards> = std::sync::LazyLock::new(|| {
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
pub struct CradleRoles {
    #[serde(rename = "source")]
    _source: serde::de::IgnoredAny,
    #[serde(rename = "posts")]
    _posts: serde::de::IgnoredAny,
    #[serde(rename = "cage")]
    _cage: serde::de::IgnoredAny,
    pub roles: [(String, u32); 5],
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
pub static CRADLE: std::sync::LazyLock<CradleRoles> = std::sync::LazyLock::new(|| {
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

pub mod boss_reward_contribution;
pub mod late_prey;
pub mod list_experience;
pub mod loot_notice;
pub mod orc_sam_backpack;

use super::operator_event;
use crate::combat::CapturedRewardPrincipal;
use crate::combat::DeathGroundContext;
use crate::combat::ProjectedCreatureDeathFacts;
use crate::combat::check_inflight_loot_mint_capacity;
use crate::combat::loot_plan_seed;
use crate::combat::plan_creature_loot;
use crate::content::creature_reward::CreatureRewardRow;
use crate::crystal_death_composition::DeathOutfitGrant;
use crate::durability::account_achievement::BossDeathAchievementRecipient;
use crate::durability::account_achievement::BossDeathAchievementWork;
use crate::foundation::ChannelRuntimeV1;
use crate::foundation::CreatureDeathOccurrenceKey;
use crate::foundation::ExactActorRef;
use crate::foundation::GameSessionId;
use crate::foundation::runtime_actor_spell_types::CombatBatchReceipt;
pub use boss_reward_contribution::FrozenBossParticipant;
use list_experience::ExperienceRoute;
use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::OnceLock;

/// KILLRW-RL-01: queued plus in-flight unsettled kills of one Channel.
pub const KILLRW_RL_01_UNSETTLED_ENTRIES_PER_CHANNEL_MAX: usize = 64;

pub type BossSlotBonuses = Vec<([u8; 16], u16)>;

#[derive(Debug)]
pub struct PreparedKillExperience {
    pub creature: String,
    pub character: [u8; 16],
    pub base: i64,
    pub event_rate: u32,
    pub amount: oteryn_simulation_determinism::ExactI64,
}

#[derive(Debug)]
pub struct PreparedKillLoot {
    pub table: crate::combat::LootTableDefinition,
    pub tutorial: Option<crate::durability::tutorial_corruptor::TutorialCorruptorClaim>,
}

/// One captured kill awaiting its settle.
#[derive(Debug, Clone)]
pub struct PendingKillSettlement {
    pub world_encounter:
        Option<crate::durability::world_event::changes::encounters::EncounterDeath>,
    pub mummy_death:
        Option<crate::durability::world_event::changes::counters::ordered_use::MummyDeath>,
    pub seasonal_boss: Option<crate::durability::world_event::changes::seasonal::BossDeath>,
    pub spider_death: Option<crate::durability::world_event::changes::variants::SpiderDeath>,
    pub world_change: Option<(
        u64,
        crate::durability::world_event::changes::counters::CreditEvent,
    )>,
    pub facts: ProjectedCreatureDeathFacts,
    pub creature: String,
    pub row: Option<Arc<CreatureRewardRow>>,
    // Retained at the same boundary as the row, including deferred type changes.
    pub world_loot_exclusion: Option<&'static str>,
    /// Crystal player.cpp:6584-6607: Soulpit stack-40 XP has no ordinary loot binding.
    pub soulpit_experience: Option<oteryn_simulation_determinism::ExactI64>,
    /// Source-qualified encounter XP retained without granting corpse/loot admission.
    pub encounter_experience: Option<oteryn_simulation_determinism::ExactI64>,
    /// A queued source onDeath must freeze its actual drop type before this
    /// entry can reserve loot capacity or start any durable settlement.
    pub source_death_pending: bool,
    /// Scheduled multipliers sampled at the source task BEGIN, before handlers.
    pub source_drop_rates: Option<oteryn_gameplay_foundation::scheduled_events::EventRates>,
    /// The copied Quest callback and ordinary drain must replay the same XP input.
    pub prepared_experience: Arc<OnceLock<PreparedKillExperience>>,
    /// Where the experience of this death goes, chosen before anything of it is written.
    pub experience_route: Arc<OnceLock<ExperienceRoute>>,
    /// The effective table and one-shot claim are frozen before the first MINT attempt.
    pub prepared_loot: Arc<OnceLock<PreparedKillLoot>>,
    /// Why the corpse holds further rolls, in the words of its loot report.
    pub loot_words: Arc<loot_notice::LootWords>,
    /// The corpse waits in the list of the Channel. A repeated settle goes on with it.
    pub recorded_corpse: Arc<OnceLock<crate::combat::RecordedCorpseLoot>>,
    pub boss_clock_settled: Arc<OnceLock<()>>,
    pub boss_clock_only: bool,
    pub source_completion: Option<
        oteryn_gameplay_entities::carrier::native_source_death::SourceCreatureDeathCompletion,
    >,
    pub bosstiary_only: Option<crate::domain::bosstiary::BosstiaryBoss>,
    pub boss_slot_bonuses: Arc<OnceLock<BossSlotBonuses>>,
    /// Capability 492: each reward recipient's Moonsilver pity bonus (permille of base),
    /// read once before the personal roll so a settlement retry re-plans the same items.
    pub boss_pity: Arc<OnceLock<BossSlotBonuses>>,
    pub boss_reward_plan:
        Arc<OnceLock<crate::durability::boss_encounter::reward_chest::BossDeathAtomicPlan>>,
    pub ground: DeathGroundContext,
    /// The killed actor whose committed corpse projection the minted corpse
    /// Item binds to (MAP-ITEM-REF-1 Part B, D607).
    pub target: ExactActorRef,
    pub activity_observed_at: Option<oteryn_simulation_determinism::SemanticTimeMicros>,
    pub activity_at_death:
        Option<Vec<oteryn_gameplay_social_rules::shared_experience::SharedExperienceActivity>>,
    pub damage_shares: Vec<crate::foundation::RewardDamageShare>,
    pub death_outfit_grant: Option<DeathOutfitGrant>,
    pub boss_achievements: Option<Arc<BossAchievementSettlement>>,
    pub death_outfit: Option<Arc<DeathOutfit>>,
    /// PREY-DIFF: freeze selection and access on the lethal turn; retries must not
    /// re-evaluate a later Premium state or attribute this kill to a successor.
    pub prey_checkpoint: Option<crate::durability::prey::PreyCheckpoint>,
    /// The Prey of the principal was not loaded at the death. The reward waits for it.
    pub late_prey: Option<late_prey::LatePrey>,
    pub forge: Option<ForgeDeath>,
    /// Special drops frozen at death and added after ordinary loot modifiers.
    pub corpse_bonus_loot: Option<Arc<CorpseBonusLoot>>,
    /// Frozen callback facts survive corpse replay and actor-slot reuse.
    pub echo: Option<super::echo_warden::rewards::EchoDeathReward>,
    pub callback_loot: Vec<crate::combat::LootDefinitionRef>,
    /// The first prepared tutorial table survives retries and retained-corpse replay.
    pub tutorial_loot: Arc<OnceLock<crate::domain::loot_data::LootTableDefinition>>,
    /// The actual copied Bakragore handler freezes one source draw before its
    /// ACK; the ordinary corpse writer remains the sole physical loot owner.
    pub source_callback_loot: Option<crate::durability::item_mint::BakragoreDeathLoot>,
    /// Frozen under the existing party/Character locks before the first commit attempt.
    /// Clones and a requeued entry retain the original recipients and occurrence IDs.
    pub task_board_recipients: Arc<OnceLock<Vec<TaskBoardKillRecipient>>>,
    /// Keep the completing death's loot bonus across partial settlement retries.
    pub talisman: Arc<OnceLock<crate::durability::bestiary_progress::CapturedBountyTalismanKill>>,
    /// W03: complete contribution census and original loot pin captured on the lethal turn.
    pub boss_reward: Option<boss_reward_contribution::FrozenBossDeath>,
    /// Nonreward Instance death metadata captured before releasing the lethal turn.
    pub activity_death: Option<CapturedActivityDeath>,
    pub grizzly: Option<Arc<super::grizzly_kills::FrozenGrizzlyDeath>>,
    pub objectives: Option<Arc<Vec<super::quest_kill_objectives::CapturedObjective>>>,
    /// §1.5: `no_progression_binding` is logged once per death.
    pub no_progression_logged: bool,
}

#[derive(Debug)]
pub struct CorpseBonusLoot {
    pub sliver: Option<crate::combat::LootTableEntry>,
    pub gems: Vec<(crate::combat::LootDefinitionRef, u32)>,
    // The mint causes and placement slots must replay after a partial settle.
    pub prepared: OnceLock<crate::combat::LootTableDefinition>,
}

#[derive(Debug, Clone, Copy)]
pub struct TaskBoardKillRecipient {
    pub fence: crate::durability::character_progression::CurrentCharacterGameplayFence,
    pub occurrence: [u8; 16],
    /// Memory knows that no task of the board wants this kill, so there is nothing to write.
    pub unwanted: bool,
}

/// A native death's authored creature identity and first observed wall clock.
/// The existing kill queue retains this beside the sealed death occurrence.
#[derive(Debug, Clone)]
pub struct CapturedActivityDeath {
    pub creature: String,
    pub died_at_unix_ms: i64,
    pub observed_at: Option<oteryn_simulation_determinism::SemanticTimeMicros>,
    pub protected_survivors: Option<bool>,
}

pub fn cradle_boss() -> &'static str {
    &CRADLE.roles[0].0
}
pub(super) fn soul_cage() -> &'static str {
    crate::content::native_soul_war_callbacks::realm::CAGE
}
impl PendingKillSettlement {
    /// The corpse that players see and that the settle does not commit.
    pub fn recorded_corpse(&self) -> Option<&crate::combat::RecordedCorpseLoot> {
        self.recorded_corpse.get()
    }

    /// A transaction is about to write the experience of this death. `false`: the list has it, and
    /// nothing may be written. A death that was here once is never put into the list, whatever
    /// became of the transaction.
    pub fn commits_experience(&self) -> bool {
        matches!(
            self.experience_route
                .get_or_init(|| ExperienceRoute::Commit),
            ExperienceRoute::Commit
        )
    }

    pub fn corpse_bonus_mint_count(&self) -> usize {
        self.corpse_bonus_loot.as_ref().map_or(0, |loot| {
            loot.gems.len() + usize::from(loot.sliver.is_some())
        })
    }

    pub fn has_boss_achievement_work(&self) -> bool {
        self.boss_achievements.is_some()
    }

    pub fn has_corpse(&self) -> bool {
        self.row
            .as_ref()
            .is_some_and(|row| row.corpse_item.is_some())
    }

    pub async fn retain_boss_achievements(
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

    pub fn experience(&self) -> Option<oteryn_simulation_determinism::ExactI64> {
        self.soulpit_experience
            .or_else(|| self.row.as_ref().map(|row| row.xp_amount))
            .or(self.encounter_experience)
    }
    pub fn event_experience_rate(&self) -> u32 {
        self.source_drop_rates.map_or(
            oteryn_gameplay_foundation::scheduled_events::NEUTRAL_RATE,
            |rates| rates.experience,
        )
    }

    pub fn base_experience(&self) -> Option<i64> {
        self.experience().map(|amount| amount.get())
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn captured_talisman(
        &self,
    ) -> Option<&crate::durability::bestiary_progress::CapturedBountyTalismanKill> {
        self.talisman.get()
    }

    pub fn for_bosstiary(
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
    pub fn without_materialization(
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
            late_prey: None,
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

/// Immutable classification and bounded recipient positions captured with the lethal event.
#[derive(Debug, Clone)]
pub struct ForgeDeath {
    pub kind: crate::domain::forge_creature::ForgeCreature,
    pub origin: crate::foundation::MovementLocalPosition,
    pub recipients: Vec<(
        ExactActorRef,
        GameSessionId,
        crate::foundation::MovementLocalPosition,
    )>,
}

/// A principal identity: the captured session and its Character lease generation.
pub type Principal = (GameSessionId, u64);

pub type BossSpawnCycle = (String, u64, crate::content::BossPolicy);

pub struct QueuedKillHead {
    pub principal: Principal,
    pub death: CreatureDeathOccurrenceKey,
    pub boss_clock_only: bool,
}

impl PendingKillSettlement {
    pub fn pending_boss_clock(&self) -> Option<&BossSpawnCycle> {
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
pub struct ReleasingMark {
    /// This mark's identity: a mark cleared and created again for the principal is another
    /// mark, and a [`KillReleaseMark`] of the first one acts on nothing.
    pub id: u64,
    pub principal: Principal,
    pub phase: ReleasePhase,
    /// The hold slot of each release between its seal and its step 5. A grace expiry and a
    /// mismatch release of one lost epoch may hold it together; one ending retryable leaves it to
    /// the other. An unknown outcome gives up its hold and keeps the mark.
    pub holders: Vec<u64>,
    /// A holder's transaction ended the session.
    pub committed: bool,
    /// Entries appended for the marked principal, each with the phase at its park.
    pub parked: Vec<(PendingKillSettlement, ReleasePhase)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceDropRefusalReason {
    InvalidBossRewardPlan,
    QueueFull,
    PrincipalGone,
}

/// Only the original terminal disposition, never a reward entry beyond KILLRW-RL-01.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RefusedSourceDrop {
    pub actor: ExactActorRef,
    pub death: CreatureDeathOccurrenceKey,
    pub reason: SourceDropRefusalReason,
}

#[derive(Debug, Default)]
pub struct KillQueueState {
    #[cfg(any(any(test, feature = "test-support"), feature = "qualification-clock"))]
    pub qualification_echo_portal: QualificationEchoPortal,
    /// Hazard drops drawn at a death and not yet realized; bounded by `HAZARD_DROP_LIMIT`.
    hazard_drops: Vec<super::hazard::HazardDeathDrop>,
    /// What followed a death and is not shown yet; the monster turn takes them.
    pub death_followups: Vec<super::death_followups::DeathFollowup>,
    /// The next deaths' (pod, Patriarch) draws, replacing the decision root's.
    #[cfg(any(test, feature = "test-support"))]
    pub forced_hazard_draws: Option<(u32, u32)>,
    /// Advisory deduplication follows the already bounded, exact corpse projections.
    pub analyser: Vec<(ExactActorRef, Arc<Mutex<super::analyser::DeathReceipts>>)>,
    boss_contributions: boss_reward_contribution::BossContributions,
    // Equipment-owner projections, independent of a held attack target or swing-cache epoch.
    pub proficiency_weapons: Vec<(ExactActorRef, GameSessionId, u64, Option<String>)>,
    pub proficiency_deaths: Vec<FrozenProficiencyDeath>,
    /// One frozen contribution per retained exact corpse projection; pruned on each death.
    pub prey_loot: Vec<(ExactActorRef, u8)>,
    /// Since when the kills of a session wait for its Prey.
    pub prey_waits: Vec<(GameSessionId, std::time::Instant)>,
    /// At most one clock per bounded native corpse projection, including settled
    /// deaths whose original command may still replay. Pruned on every capture.
    death_clocks: Vec<(ExactActorRef, CapturedActivityDeath)>,
    /// Same retained-projection bound as death_clocks; no uncommitted death is
    /// recovered across a lost scope incarnation (D52).
    pub tutorial_loot: Vec<(
        ExactActorRef,
        Arc<OnceLock<crate::domain::loot_data::LootTableDefinition>>,
    )>,
    /// One terminal refusal per pending native death or retained corpse projection.
    /// Their existing carrier ceilings bound this metadata; no loot or principal is retained.
    pub source_refusals: Vec<RefusedSourceDrop>,
    pub queued: VecDeque<PendingKillSettlement>,
    /// Admission order survives retries and release parks. Bounded by KILLRW-RL-01.
    pub accepted_order: VecDeque<CreatureDeathOccurrenceKey>,
    /// Each in-flight entry's death, principal and killed actor.
    pub in_flight: Vec<(
        CreatureDeathOccurrenceKey,
        Principal,
        ExactActorRef,
        Vec<GameSessionId>,
    )>,
    reserved_loot_mints: usize,
    /// W22c: MINTs an in-flight settle reserved on top of its take (a Wealth Duplex roll).
    extra_loot_mints: Vec<(CreatureDeathOccurrenceKey, usize)>,
    pub releasing: Vec<ReleasingMark>,
    /// The last mark id or hold slot given out.
    last_id: u64,
}

impl KillQueueState {
    pub fn prune_source_refusals(&mut self, runtime: &ChannelRuntimeV1) {
        self.source_refusals.retain(|refused| {
            runtime.retains_corpse_projection(refused.actor)
                || runtime.source_creature_death_pending(refused.actor) == Ok(true)
        });
    }

    pub fn refuse_source_drop(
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

    pub fn entries(&self) -> usize {
        self.queued.len()
            + self.in_flight.len()
            + self
                .releasing
                .iter()
                .map(|mark| mark.parked.len())
                .sum::<usize>()
    }

    pub fn mark(&mut self, principal: Principal) -> Option<&mut ReleasingMark> {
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
    pub Arc<KillQueueCore>,
    pub Arc<Mutex<super::grizzly_kills::GrizzlyCaptureCache>>,
    pub Arc<super::public_kill_statistics::CaptureQueue>,
    pub Arc<Mutex<super::quest_kill_objectives::ObjectiveCaptureCache>>,
);

#[derive(Debug, Default)]
pub struct KillQueueCore {
    pub state: Mutex<KillQueueState>,
    kill_notices: OnceLock<std::sync::Weak<super::raid_notices::ServerMessageHub>>,
}

#[cfg(any(any(test, feature = "test-support"), feature = "qualification-clock"))]
#[derive(Debug, Default, PartialEq, Eq)]
pub enum QualificationEchoPortal {
    #[default]
    Disabled,
    Armed,
    Scheduled([u8; 16]),
}

#[derive(Debug, Clone)]
pub struct FrozenProficiencyContributor {
    pub actor: ExactActorRef,
    pub session: GameSessionId,
    pub last_damage_at_ms: u64,
    pub weapon: String,
}

#[derive(Debug, Clone)]
pub struct FrozenProficiencyDeath {
    pub target: ExactActorRef,
    pub occurrence: [u8; 16],
    pub contributors: Vec<FrozenProficiencyContributor>,
    pub reward_principal_gone: bool,
}

impl KillSettlementQueue {
    fn core(&self) -> &KillQueueCore {
        &self.0
    }

    #[cfg(any(any(test, feature = "test-support"), feature = "qualification-clock"))]
    pub fn enable_qualification_echo_portal(&self) {
        self.state().qualification_echo_portal = QualificationEchoPortal::Armed;
    }

    #[cfg(any(any(test, feature = "test-support"), feature = "qualification-clock"))]
    pub fn qualification_echo_raid(&self, occurrence: [u8; 16]) -> bool {
        self.state().qualification_echo_portal == QualificationEchoPortal::Scheduled(occurrence)
    }

    #[cfg(any(any(test, feature = "test-support"), feature = "qualification-clock"))]
    pub fn consume_qualification_echo_portal(&self) {
        self.state().qualification_echo_portal = QualificationEchoPortal::Disabled;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn force_hazard_draws(&self, pod: u32, patriarch: u32) {
        self.state().forced_hazard_draws = Some((pod, patriarch));
    }

    pub fn push_hazard_drop(&self, drop: super::hazard::HazardDeathDrop) {
        const HAZARD_DROP_LIMIT: usize = 64;
        let mut state = self.state();
        if state.hazard_drops.len() < HAZARD_DROP_LIMIT {
            state.hazard_drops.push(drop);
        }
    }

    pub fn take_hazard_drops(&self) -> Vec<super::hazard::HazardDeathDrop> {
        std::mem::take(&mut self.state().hazard_drops)
    }

    pub fn take_death_followups(&self) -> Vec<super::death_followups::DeathFollowup> {
        std::mem::take(&mut self.state().death_followups)
    }

    pub fn bind_kill_notices(&self, hub: &Arc<super::raid_notices::ServerMessageHub>) {
        self.core().kill_notices.get_or_init(|| Arc::downgrade(hub));
    }

    pub fn publish_boss_defeat(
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

    pub fn statistics(&self) -> &super::public_kill_statistics::CaptureQueue {
        &self.2
    }

    /// Freeze the actual current native drop row at deferred task BEGIN,
    /// before any old row can reserve MINT capacity. Retries use the stored
    /// BEGIN rather than a later live type. Rowless source actors still own a
    /// deferred task independently of the ordinary reward queue.
    pub fn freeze_source_drop_profile(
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

    pub fn retain_bakragore_source_loot(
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
                || entry.creature != BAKRAGORE_KEY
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

    pub fn has_source_drop(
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
    pub fn source_drop_refusal(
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
    pub fn complete_source_drop(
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

    pub fn analyser_receipts(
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
    pub fn ordered_head(&self) -> Result<Option<QueuedKillHead>, ()> {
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

    pub fn pending_boss_death(
        &self,
        death: CreatureDeathOccurrenceKey,
    ) -> Option<Box<PendingKillSettlement>> {
        self.state()
            .queued
            .iter()
            .find(|entry| entry.facts.death == death && entry.pending_boss_clock().is_some())
            .map(|entry| Box::new(entry.clone()))
    }

    pub fn finish_boss_clock_only(&self, death: CreatureDeathOccurrenceKey) {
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

    #[cfg(any(test, feature = "test-support"))]
    pub fn ordered_principal(&self) -> Result<Option<Principal>, ()> {
        self.ordered_head()
            .map(|head| head.map(|head| head.principal))
    }

    /// A sealed park predates the release commit point, so put it back before
    /// draining. A committing mark belongs to a release already sent and can only
    /// be reconciled; its later parks must never be settled for that release.
    pub fn prepare_ordered_release(&self, principal: Principal) -> bool {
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
    pub fn pending_principals(&self) -> Option<Vec<GameSessionId>> {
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

    pub fn has_pending(&self) -> bool {
        self.state().entries() != 0
    }

    /// The owner may retire only after queued deaths, executing settlements and
    /// retained actor-end release holds have all completed. Historical death
    /// memos do not represent pending work.
    pub fn activity_retirement_drained(&self) -> bool {
        let state = self.state();
        state.queued.is_empty()
            && state.in_flight.is_empty()
            && state.releasing.is_empty()
            && state.reserved_loot_mints == 0
    }

    /// Actor-end saves drain deaths to which this session contributed, including another
    /// principal's queue. An in-flight settle must finish before the contributor can save.
    pub fn proficiency_principals(&self, session: GameSessionId) -> Vec<GameSessionId> {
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
    pub fn proficiency_equipment(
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
    pub fn activity_proficiency_equipment(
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

    pub fn freeze_proficiency(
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
    pub fn state(&self) -> MutexGuard<'_, KillQueueState> {
        self.core()
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub fn blocks_prey(&self, character: &[u8; 16]) -> bool {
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

    pub fn prey_at_death(
        &self,
        runtime: &ChannelRuntimeV1,
        target: ExactActorRef,
        percent: u8,
    ) -> u8 {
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

    #[cfg(any(test, feature = "test-support"))]
    pub fn seed_herald_death_clock(&self, actor: ExactActorRef, deadline: i64) {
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

    #[cfg(any(test, feature = "test-support"))]
    pub fn herald_death_times(&self, actor: ExactActorRef) -> Option<(i64, u64)> {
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

    pub fn freeze_death_clock(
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

    pub fn freeze_tutorial_loot(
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

    pub fn holds_death(&self, death: CreatureDeathOccurrenceKey) -> bool {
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
    pub fn held_targets(&self) -> Vec<ExactActorRef> {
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

    pub fn core_head(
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
    #[cfg(any(test, feature = "test-support"))]
    pub fn core_head_for_test(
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

    #[cfg(any(test, feature = "test-support"))]
    pub fn has_session(&self, session: GameSessionId) -> bool {
        self.state()
            .queued
            .iter()
            .any(|e| e.facts.principal.session == session)
    }

    /// One critical section: the first entry of `session` at `lease_generation` reserves its
    /// planned loot MINTs and moves in flight. A plan error reserves nothing; the settle then
    /// reports it.
    #[cfg(any(test, feature = "test-support"))]
    pub fn take(&self, session: GameSessionId, lease_generation: u64) -> TakeOutcome {
        self.take_inner(session, lease_generation, false, None)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn take_ordered(&self, session: GameSessionId, lease_generation: u64) -> TakeOutcome {
        self.take_inner(session, lease_generation, true, None)
    }

    pub fn take_inner(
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
    pub fn ensure_loot_mint_reservation(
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
    #[cfg(any(test, feature = "test-support"))]
    pub fn holders(&self, principal: Principal) -> Option<usize> {
        self.state().mark(principal).map(|mark| mark.holders.len())
    }

    /// Every hold slot still counted on any mark.
    #[cfg(any(test, feature = "test-support"))]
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
    #[cfg(any(test, feature = "test-support"))]
    pub fn parked(&self, principal: Principal) -> Option<(ReleasePhase, Vec<ReleasePhase>)> {
        let mut state = self.state();
        state.mark(principal).map(|mark| {
            (
                mark.phase,
                mark.parked.iter().map(|(_, phase)| *phase).collect(),
            )
        })
    }

    #[cfg(any(test, feature = "test-support"))]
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
pub fn apply_scheduled_loot_rate(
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
    pub queue: KillSettlementQueue,
    pub death: CreatureDeathOccurrenceKey,
    pub entry: Option<PendingKillSettlement>,
    pub loot_mints: usize,
    pub inflight_before: usize,
    pub event_rates: oteryn_gameplay_foundation::scheduled_events::EventRates,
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
    pub fn mark_no_progression_logged(&mut self) -> Option<String> {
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

pub fn refuse(reason: &str, creature: &str) {
    operator_event(&format!(
        "kill_reward_refused reason={reason} creature={creature}"
    ));
}

pub fn exclude_world_loot(row: &mut Arc<CreatureRewardRow>, excluded: Option<&str>) {
    if let Some(item) = excluded {
        Arc::make_mut(row)
            .loot_table
            .entries
            .retain(|entry| entry.item.production_key != item);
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

impl SettleReport {
    /// The outcome is unknown and the entry is settled again. Logs the line that asked for it.
    #[must_use]
    #[track_caller]
    pub fn retry() -> Self {
        operator_event(&format!(
            "event=kill_settlement_retry at={}",
            std::panic::Location::caller()
        ));
        Self {
            verdict: SettleVerdict::Retry,
            no_progression: false,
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
    pub principal: Principal,
    pub mark: u64,
    pub slot: u64,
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

#[derive(Debug)]
pub struct BossAchievementSettlement {
    pub work: BossDeathAchievementWork,
    // Once the rewards resolve, a grant-only retry does not need the live corpse.
    pub settled_rewards: OnceLock<SettleReport>,
}

#[derive(Debug)]
pub struct DeathOutfit {
    pub outfit: &'static str,
    pub recipients: Vec<BossDeathAchievementRecipient>,
}

#[cfg(any(test, feature = "test-support"))]
impl KillSettlementQueue {
    /// The queued deaths have no reward row, as a creature whose rewards the content leaves out.
    pub fn without_reward_rows(&self) {
        for entry in &mut self.state().queued {
            entry.soulpit_experience = None;
            entry.row = None;
            // An ordinary death always carries its quest capture; a Soulpit death has none.
            entry.grizzly.get_or_insert_with(Arc::default);
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DrainOutcome {
    Drained,
    /// An entry's outcome is unknown or its MINTs wait for capacity; it stays queued.
    Deferred,
}

/// Where a lethal arm appends: the Channel's queue and the active generation's reward rows.
#[derive(Clone, Copy)]
pub struct KillSink<'a> {
    pub prey: Option<&'a crate::gameplay_transport::actor_spell::ChannelSpellStates>,
    pub activity: &'a [oteryn_gameplay_social_rules::shared_experience::SharedExperienceActivity],
    pub queue: &'a KillSettlementQueue,
    pub rewards: &'a CreatureRewardTable,
    /// The imported Charm catalogue the loot owner's Gut Charm resolves in (W22b).
    pub charms: Option<&'a crate::content::charm_source::CanonicalCharmCatalogue>,
}

impl KillSink<'_> {
    /// The scene of one subscriber call; `runtime` is lent for that call only.
    pub fn scene<'r>(&'r self, runtime: &'r mut ChannelRuntimeV1) -> DeathScene<'r> {
        DeathScene {
            runtime,
            queue: self.queue,
            states: self.prey,
        }
    }
}

pub fn progression_failure(error: CharacterProgressionError) -> DurabilityError {
    match error {
        CharacterProgressionError::Unavailable(error) => error,
        _ => DurabilityError::CommitRejected,
    }
}
