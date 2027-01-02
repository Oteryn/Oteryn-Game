//! D151: actual paid casts accumulate training in the player's existing state.
//! A level advance/checkpoint is staged before mutation and exposed only after
//! its genuine Character build receipt commits in the shared transaction.
use crate::durability::character_build::{
    BuildCause, BuildChangeRequest, BuildFormula, BuildOccurrence, CommittedBuildChange,
    DurableBuildState, MAX_BUILD_PROGRESS,
};

use oteryn_gameplay_foundation::scheduled_events::{current_rates, scale_gain};
use oteryn_gameplay_progression::hit_training::{HitTrainingCounters, SkillFamily};

pub use crate::content::training_formula::{CompiledTrainingFormula, TrainingError};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveManaTraining {
    durable: DurableBuildState,
    pending_mana: u64,
    /// W2b: skill tries from hits, banked only by a checkpoint receipt (never by a cast, whose
    /// paid successor keeps the owned skill levels).
    pending_skills: [u64; 7],
    hits: HitTrainingCounters,
    checkpoint_started_micros: Option<u64>,
    last_cast_micros: Option<u64>,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedManaTraining {
    before: LiveManaTraining,
    after: LiveManaTraining,
    pub request: BuildChangeRequest,
    /// Hits resolved while this checkpoint is retained for replay. They cannot touch the live
    /// training (the replay commits only onto its exact `before`), so they wait here and merge
    /// into `after` with the receipt.
    post_checkpoint: Option<PostCheckpointTries>,
}
/// Skill tries and hit streaks after a retained checkpoint was prepared.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PostCheckpointTries {
    pending_skills: [u64; 7],
    hits: HitTrainingCounters,
    started_micros: u64,
    last_micros: u64,
}
#[allow(
    clippy::large_enum_variant,
    reason = "transient owner result; boxing would add an allocation to the owner turn"
)]
pub enum TrainingStage {
    Live(LiveManaTraining),
    Durable(PreparedManaTraining),
}
fn mana_training_gain(paid: u32) -> u64 {
    scale_gain(u64::from(paid), current_rates().skill)
}

const CHECKPOINT_CADENCE_MICROS: u64 = 60_000_000;

impl LiveManaTraining {
    pub fn from_owned_build(build: &DurableBuildState) -> Self {
        Self {
            durable: build.clone(),
            pending_mana: 0,
            pending_skills: [0; 7],
            hits: HitTrainingCounters::default(),
            checkpoint_started_micros: None,
            last_cast_micros: None,
        }
    }
    pub fn pending_skills(&self) -> [u64; 7] {
        self.pending_skills
    }
    /// Whether the pending tries of `family` reach its next level.
    fn skill_level_due(
        &self,
        formula: &CompiledTrainingFormula,
        family: SkillFamily,
    ) -> Result<bool, TrainingError> {
        skill_level_due(
            formula,
            self.durable.vocation(),
            family,
            self.durable.skills()[family.index()],
            self.pending_skills[family.index()],
        )
    }
    /// Whether pending mana or any pending skill tries reach a level now.
    fn level_due(&self, formula: &CompiledTrainingFormula) -> bool {
        level_due(
            formula,
            self.durable.vocation(),
            self.durable.magic(),
            self.pending_mana,
            self.durable.legacy_mana(),
            self.durable.skills(),
            self.pending_skills,
        )
    }
    /// The hit streaks the caller resolves a hit with, before it records the tries.
    pub fn hits_mut(&mut self) -> &mut HitTrainingCounters {
        &mut self.hits
    }
    /// Bank `tries` for `family` live. The next checkpoint (tick, logout) commits them; one that
    /// reaches a level writes at once, as A13 §2 requires.
    pub fn record_skill_tries(
        &mut self,
        family: SkillFamily,
        tries: u64,
        now: u64,
    ) -> Result<(), TrainingError> {
        if tries == 0 {
            return Ok(());
        }
        let now = self.not_before_the_last_change(now);
        let pending = &mut self.pending_skills[family.index()];
        *pending = pending.saturating_add(tries).min(MAX_BUILD_PROGRESS);
        self.checkpoint_started_micros.get_or_insert(now);
        self.last_cast_micros = Some(now);
        Ok(())
    }
    /// A swing or shot takes its time before it waits for its payment. A save of the training may
    /// come in between; the tries and the mana are earned all the same and count from that save.
    fn not_before_the_last_change(&self, now: u64) -> u64 {
        self.last_cast_micros
            .map_or(now, |previous| previous.max(now))
    }
    /// Bank the mana of one paid action live. Whoever saves the training takes it along.
    fn bank_mana(&mut self, paid_mana: u32, now: u64) {
        let now = self.not_before_the_last_change(now);
        self.pending_mana = self
            .pending_mana
            .saturating_add(mana_training_gain(paid_mana))
            .min(MAX_BUILD_PROGRESS);
        if self.pending_mana > 0 {
            self.checkpoint_started_micros.get_or_insert(now);
        }
        self.last_cast_micros = Some(now);
    }
    pub fn durable(&self) -> &DurableBuildState {
        &self.durable
    }
    pub fn pending_mana(&self) -> u64 {
        self.pending_mana
    }
    pub fn prepare_paid_cast(
        &self,
        paid_mana: u32,
        now: u64,
        formula: &CompiledTrainingFormula,
        occurrence: BuildOccurrence,
    ) -> Result<TrainingStage, TrainingError> {
        self.prepare_delta(paid_mana, now, formula, occurrence, false, false)
    }
    /// `with_skills`: a checkpoint also banks the pending skill tries; a cast banks mana only.
    fn prepare_delta(
        &self,
        paid_mana: u32,
        now: u64,
        formula: &CompiledTrainingFormula,
        occurrence: BuildOccurrence,
        force: bool,
        with_skills: bool,
    ) -> Result<TrainingStage, TrainingError> {
        if self.last_cast_micros.is_some_and(|previous| now < previous) {
            return Err(TrainingError::StaleTime);
        }
        let mut live = self.clone();
        live.pending_mana = live
            .pending_mana
            .saturating_add(mana_training_gain(paid_mana))
            .min(MAX_BUILD_PROGRESS);
        live.last_cast_micros = Some(now);
        let skills_pending = live.pending_skills.iter().any(|tries| *tries > 0);
        if live.pending_mana == 0 && !(with_skills && skills_pending) {
            return Ok(TrainingStage::Live(live));
        }
        let started = *live.checkpoint_started_micros.get_or_insert(now);
        let vocation = self.durable.vocation();
        if formula.required(vocation, 0, 1).is_none() {
            return Err(TrainingError::UnknownVocation);
        }
        let (magic, legacy) = advance_magic(
            formula,
            vocation,
            self.durable.magic(),
            self.durable.legacy_mana(),
            live.pending_mana,
        );
        let mut advanced = magic.0 != self.durable.magic().0;
        let mut skills = self.durable.skills();
        if with_skills {
            for (index, skill) in skills.iter_mut().enumerate() {
                let next = advance(
                    formula,
                    vocation,
                    index + 1,
                    *skill,
                    live.pending_skills[index],
                );
                advanced |= next.0 != skill.0;
                *skill = next;
            }
        }
        if !force && !advanced && now.saturating_sub(started) < CHECKPOINT_CADENCE_MICROS {
            return Ok(TrainingStage::Live(live));
        }
        let after = DurableBuildState::new(vocation, magic, skills)
            .map_err(|_| TrainingError::InvalidBuild)?
            .with_legacy_mana(legacy);
        // A cast leaves the skill tries pending in their original checkpoint window, so casting
        // never postpones them: the next tick past that window banks them.
        let (pending_skills, checkpoint_started_micros) = if with_skills || !skills_pending {
            ([0; 7], None)
        } else {
            (live.pending_skills, Some(started))
        };
        let request = BuildChangeRequest {
            occurrence,
            cause: BuildCause::Training,
            before: self.durable.clone(),
            after: after.clone(),
            pruned_stance: None,
        };
        Ok(TrainingStage::Durable(PreparedManaTraining {
            before: self.clone(),
            after: LiveManaTraining {
                durable: after,
                pending_mana: 0,
                pending_skills,
                hits: live.hits,
                checkpoint_started_micros,
                last_cast_micros: Some(now),
            },
            request,
            post_checkpoint: None,
        }))
    }
}
impl LiveManaTraining {
    pub fn prepare_checkpoint(
        &self,
        now: u64,
        formula: &CompiledTrainingFormula,
        occurrence: BuildOccurrence,
        force: bool,
    ) -> Result<Option<PreparedManaTraining>, TrainingError> {
        match self.prepare_delta(0, now, formula, occurrence, force, true)? {
            TrainingStage::Live(_) => Ok(None),
            TrainingStage::Durable(value) => Ok(Some(value)),
        }
    }
}

/// Bank `pending` onto `(level, progress)` of `family` (0 magic, 1..=7 the skills): every level
/// the formula reaches advances; progress saturates at the stored bound.
pub use oteryn_gameplay_progression::mana_training::{
    advance, advance_magic, level_due, skill_level_due,
};

impl PreparedManaTraining {
    pub fn commit(
        self,
        current: &LiveManaTraining,
        receipt: &CommittedBuildChange,
    ) -> Result<LiveManaTraining, TrainingError> {
        if current != &self.before
            || receipt.occurrence != self.request.occurrence
            || receipt.cause != BuildCause::Training
            || receipt.before != self.request.before
            || receipt.after != self.request.after
            || receipt.pruned_stance.is_some()
        {
            return Err(TrainingError::StaleReceipt);
        }
        Ok(self.after)
    }
    /// `after` with the hits resolved since this checkpoint was prepared.
    fn after_with_post_checkpoint(&self) -> LiveManaTraining {
        let mut next = self.after.clone();
        if let Some(post) = self.post_checkpoint {
            for (pending, tries) in next.pending_skills.iter_mut().zip(post.pending_skills) {
                *pending = pending.saturating_add(tries).min(MAX_BUILD_PROGRESS);
            }
            next.hits = post.hits;
            let started = next
                .checkpoint_started_micros
                .map_or(post.started_micros, |value| value.min(post.started_micros));
            next.checkpoint_started_micros = Some(started);
            next.last_cast_micros = next.last_cast_micros.max(Some(post.last_micros));
        }
        next
    }
}

#[cfg(test)]
#[path = "mana_training_tests.rs"]
mod tests;

/// A paid caster's training transition, staged without changing the actor.
/// The durable branch cannot install its new level without a real build receipt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedPlayerTraining {
    before: LiveManaTraining,
    live_after: Option<LiveManaTraining>,
    durable: Option<PreparedManaTraining>,
    installation: Option<PreparedTrainingInstall>,
    source_training_mana: u32,
}
#[derive(Debug, Clone, PartialEq, Eq)]
struct PreparedTrainingInstall {
    after: LiveManaTraining,
    witness: TrainingPaymentWitness,
}
impl super::cast::PlayerSpellState {
    pub fn enable_owned_training(
        &mut self,
        build: &DurableBuildState,
        formula: &CompiledTrainingFormula,
    ) -> Result<(), TrainingError> {
        if super::Vocation::from_key(build.vocation()) != Some(self.character_facts().vocation)
            || u32::from(build.magic().0) != self.character_facts().magic_level
            || formula.required(build.vocation(), 0, 1).is_none()
        {
            return Err(TrainingError::InvalidBuild);
        }
        match &self.training {
            Some(current) if current.durable() != build => Err(TrainingError::InvalidBuild),
            Some(_) => Ok(()),
            None => {
                self.training = Some(LiveManaTraining::from_owned_build(build));
                Ok(())
            }
        }
    }
    pub fn prepare_paid_training(
        &self,
        paid: &Self,
        anchor: &super::combat_batch::SpellAnchor,
        formula: &CompiledTrainingFormula,
        occurrence: BuildOccurrence,
        now: u64,
    ) -> Result<PreparedPlayerTraining, TrainingError> {
        self.prepare_training_with_source_mana(
            paid,
            anchor,
            formula,
            occurrence,
            now,
            anchor.paid_mana,
        )
    }
    /// Summon and Convince source scripts train their qualified Creature mana
    /// cost even when the actual account-owned InfiniteMana flag skips deduction.
    /// A primitive supplied amount cannot authorize this exception.
    pub fn prepare_direct_acquisition_training(
        &self,
        paid: &Self,
        anchor: &super::combat_batch::SpellAnchor,
        formula: &CompiledTrainingFormula,
        occurrence: BuildOccurrence,
        now: u64,
        acquisition: &super::companion_lifecycle::DirectCompanionReservation,
    ) -> Result<PreparedPlayerTraining, TrainingError> {
        if acquisition.mana_to_deduct() != anchor.paid_mana {
            return Err(TrainingError::InvalidBuild);
        }
        self.prepare_training_with_source_mana(
            paid,
            anchor,
            formula,
            occurrence,
            now,
            acquisition.mana_spent(),
        )
    }
    fn prepare_training_with_source_mana(
        &self,
        paid: &Self,
        anchor: &super::combat_batch::SpellAnchor,
        formula: &CompiledTrainingFormula,
        occurrence: BuildOccurrence,
        now: u64,
        source_training_mana: u32,
    ) -> Result<PreparedPlayerTraining, TrainingError> {
        let source_training_mana = if self.drome_practice {
            0
        } else {
            source_training_mana
        };
        if !paid.paid_successor_of(self, anchor) || paid.training != self.training {
            return Err(TrainingError::InvalidBuild);
        }
        let current = self.training.as_ref().ok_or(TrainingError::InvalidBuild)?;
        let stage = if self.training_listed {
            let mut live = current.clone();
            live.bank_mana(source_training_mana, now);
            TrainingStage::Live(live)
        } else {
            current.prepare_paid_cast(source_training_mana, now, formula, occurrence)?
        };
        let (live_after, durable) = match stage {
            TrainingStage::Live(live) => (Some(live), None),
            TrainingStage::Durable(prepared) => (None, Some(prepared)),
        };
        // Every successor/witness allocation is complete before the committing
        // SQL await. The eventual receipt only qualifies these exact data.
        let after = match (&live_after, &durable) {
            (Some(after), None) => after.clone(),
            (None, Some(prepared)) => prepared.after.clone(),
            _ => return Err(TrainingError::InvalidBuild),
        };
        let installation = PreparedTrainingInstall {
            witness: TrainingPaymentWitness {
                before: current.clone(),
                after: after.clone(),
                paid_mana: anchor.paid_mana,
                source_training_mana,
            },
            after,
        };
        Ok(PreparedPlayerTraining {
            before: current.clone(),
            live_after,
            durable,
            installation: Some(installation),
            source_training_mana,
        })
    }
}
impl PreparedPlayerTraining {
    pub fn request(&self) -> Option<&BuildChangeRequest> {
        self.durable.as_ref().map(|value| &value.request)
    }
    /// The caller installs this fully prepared successor with its physical batch.
    /// Call before any owner mutation; mismatch leaves the actual state untouched.
    pub fn prepare_install(
        &mut self,
        current: &super::cast::PlayerSpellState,
        paid: &mut super::cast::PlayerSpellState,
        anchor: &super::combat_batch::SpellAnchor,
        receipt: Option<&CommittedBuildChange>,
    ) -> Result<(), TrainingError> {
        self.check_install(current, paid, anchor, receipt)?;
        self.install_into(paid);
        Ok(())
    }

    /// The borrowing check of [`Self::prepare_install`] (ARCH-SPELL-LOCK-2 §1.6): it takes
    /// nothing from the prepared training and changes no payment.
    pub fn check_install(
        &self,
        current: &super::cast::PlayerSpellState,
        paid: &super::cast::PlayerSpellState,
        anchor: &super::combat_batch::SpellAnchor,
        receipt: Option<&CommittedBuildChange>,
    ) -> Result<(), TrainingError> {
        if current.training.as_ref() != Some(&self.before)
            || !paid.paid_successor_of(current, anchor)
            || paid.training != current.training
        {
            return Err(TrainingError::InvalidBuild);
        }
        let expected_after = match (&self.live_after, &self.durable, receipt) {
            (Some(live), None, None) => live,
            (None, Some(prepared), Some(receipt)) => {
                if receipt.occurrence != prepared.request.occurrence
                    || receipt.cause != BuildCause::Training
                    || receipt.before != prepared.request.before
                    || receipt.after != prepared.request.after
                    || receipt.pruned_stance.is_some()
                    || prepared.before != self.before
                {
                    return Err(TrainingError::StaleReceipt);
                }
                &prepared.after
            }
            _ => return Err(TrainingError::StaleReceipt),
        };
        let installation = self
            .installation
            .as_ref()
            .ok_or(TrainingError::StaleReceipt)?;
        if &installation.after != expected_after
            || installation.witness.before != self.before
            || installation.witness.after != installation.after
            || installation.witness.paid_mana != anchor.paid_mana
            || installation.witness.source_training_mana != self.source_training_mana
        {
            return Err(TrainingError::StaleReceipt);
        }
        Ok(())
    }

    /// The payment [`Self::install_into`] would produce, for the phase-1 checks that follow it.
    /// It clones and takes nothing.
    pub fn qualified_preview(
        &self,
        paid: &super::cast::PlayerSpellState,
    ) -> Result<super::cast::PlayerSpellState, TrainingError> {
        let installation = self
            .installation
            .as_ref()
            .ok_or(TrainingError::StaleReceipt)?;
        let mut preview = paid.clone();
        preview.facts.magic_level = u32::from(installation.after.durable().magic().0);
        preview.training_payment = Some(installation.witness.clone());
        preview.training = Some(installation.after.clone());
        Ok(preview)
    }

    /// The infallible move, only after [`Self::check_install`] passed under the same guards.
    #[allow(
        clippy::expect_used,
        reason = "post-validation commit invariant; a fallible exit here would leave a partial owner write"
    )]
    pub fn install_into(&mut self, paid: &mut super::cast::PlayerSpellState) {
        // No clone, allocation, calculation or fallible branch remains.
        let installation = self
            .installation
            .take()
            .expect("validated allocated training successor");
        paid.facts.magic_level = u32::from(installation.after.durable().magic().0);
        paid.training_payment = Some(installation.witness);
        paid.training = Some(installation.after);
    }
}

/// Private construction follows complete staging and actual receipt validation.
/// This proves only the training/payment data relation; current authority is
/// checked independently at the physical owner mutation boundary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrainingPaymentWitness {
    before: LiveManaTraining,
    after: LiveManaTraining,
    paid_mana: u32,
    source_training_mana: u32,
}
impl TrainingPaymentWitness {
    pub fn matches(
        &self,
        before: Option<&LiveManaTraining>,
        after: Option<&LiveManaTraining>,
        paid_mana: u32,
        before_facts: super::cast::CharacterCastFacts,
        mut after_facts: super::cast::CharacterCastFacts,
    ) -> bool {
        let trained_magic = u32::from(self.after.durable().magic().0);
        if after_facts.magic_level != trained_magic {
            return false;
        }
        after_facts.magic_level = before_facts.magic_level;
        before == Some(&self.before)
            && after == Some(&self.after)
            && paid_mana == self.paid_mana
            && before_facts == after_facts
    }
}

/// The outcome of [`super::cast::PlayerSpellState::train_skill`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TrainedSkill {
    pub tries: u64,
    /// The pending tries reach a level: the caller saves the checkpoint now.
    pub checkpoint_due: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RetainedTrainingCheckpoint {
    pub fence: crate::durability::character_progression::CurrentCharacterGameplayFence,
    pub prepared: PreparedManaTraining,
    pub formula_digest: [u8; 32],
    installation: TrainingInstallation,
}

#[derive(Debug, Clone)]
struct TrainingInstallation(std::sync::Arc<std::sync::atomic::AtomicBool>);

impl PartialEq for TrainingInstallation {
    fn eq(&self, other: &Self) -> bool {
        std::sync::Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for TrainingInstallation {}

impl RetainedTrainingCheckpoint {
    pub fn new(
        fence: crate::durability::character_progression::CurrentCharacterGameplayFence,
        prepared: PreparedManaTraining,
        formula_digest: [u8; 32],
    ) -> Self {
        Self {
            fence,
            prepared,
            formula_digest,
            installation: TrainingInstallation(Default::default()),
        }
    }

    /// This exact checkpoint was installed by an owner turn while another
    /// reader retained it. Later checkpoints do not erase the acknowledgement.
    pub fn was_installed(&self) -> bool {
        self.installation
            .0
            .load(std::sync::atomic::Ordering::Acquire)
    }
}

impl super::cast::PlayerSpellState {
    pub fn prepare_training_checkpoint(
        &self,
        now: u64,
        formula: &CompiledTrainingFormula,
        occurrence: BuildOccurrence,
        force: bool,
    ) -> Result<Option<PreparedManaTraining>, TrainingError> {
        self.training
            .as_ref()
            .map(|value| value.prepare_checkpoint(now, formula, occurrence, force))
            .transpose()
            .map(Option::flatten)
    }
    pub fn commit_training_checkpoint(
        &mut self,
        prepared: PreparedManaTraining,
        receipt: &CommittedBuildChange,
    ) -> Result<(), TrainingError> {
        let current = self.training.as_ref().ok_or(TrainingError::InvalidBuild)?;
        // The post-checkpoint hits bank on the retained copy; the caller may pass a clone.
        let mut prepared = prepared;
        if let Some(retained) = self.training_checkpoint.as_ref() {
            if retained.prepared.request != prepared.request {
                return Err(TrainingError::StaleReceipt);
            }
            prepared.post_checkpoint = retained.prepared.post_checkpoint;
        }
        let next = prepared.after_with_post_checkpoint();
        prepared.commit(current, receipt)?;
        self.facts.magic_level = u32::from(next.durable().magic().0);
        // A banked skill level is live only now, after its receipt (A13 §2).
        if self.owned_skills.is_some() {
            self.owned_skills = Some(next.durable().skills().map(|(level, _)| level));
        }
        self.training = Some(next);
        self.training_payment = None;
        if let Some(retained) = self.training_checkpoint.take() {
            retained
                .installation
                .0
                .store(true, std::sync::atomic::Ordering::Release);
        }
        Ok(())
    }
    /// DEATH-ML-LOSS-1 (A13 §4.6, CP D1433): a committed death lowered the durable build to
    /// `build`, so the live actor continues from it. Owned training restarts from `build` with
    /// nothing pending, the magic level and owned skill levels drop to its levels, and every
    /// pre-death checkpoint and payment witness is retired: the next training save submits
    /// `build` as its `before`. The caller drained pending training before the death.
    pub fn rebase_after_death(&mut self, build: &DurableBuildState) {
        if self.training.is_some() {
            self.training = Some(LiveManaTraining::from_owned_build(build));
        }
        self.facts.magic_level = u32::from(build.magic().0);
        if self.owned_skills.is_some() {
            self.owned_skills = Some(build.skills().map(|(level, _)| level));
        }
        self.training_checkpoint = None;
        self.training_payment = None;
    }
}
impl super::cast::PlayerSpellState {
    /// From here on the list of the Channel saves the training. A paid action then banks its mana
    /// and never writes the build, also when it reaches a level: the stored build that such a
    /// write starts from is behind memory until the list is saved. The next record of the list
    /// takes the level. A list that is off leaves it to the checkpoint of the training tick.
    /// Never while a cast of the actor is prepared: its snapshot must stay the live state.
    pub fn train_through_the_list(&mut self) {
        self.training_listed = true;
    }
    /// The build that the actor plays with. `stored` is what the database holds, which is behind
    /// while an entry of the list with training waits.
    pub fn played_build<'a>(&'a self, stored: &'a DurableBuildState) -> &'a DurableBuildState {
        match &self.training {
            Some(training)
                if self.training_listed && training.durable.vocation() == stored.vocation() =>
            {
                &training.durable
            }
            _ => stored,
        }
    }
    /// Whether a forced checkpoint now has anything to write: a retained checkpoint to replay or
    /// unbanked training mana or skill tries. A read-only in-memory check (OPS-SAVE-2 shutdown
    /// pre-filter).
    pub fn has_training_to_flush(&self) -> bool {
        self.training_checkpoint.is_some()
            || self.training.as_ref().is_some_and(|value| {
                value.pending_mana > 0 || value.pending_skills.iter().any(|tries| *tries > 0)
            })
    }
    /// The auto-attack owner pays one qualified weapon shot. Training banks with ordinary
    /// mana training and is checkpointed by its existing level/cadence/logout saves.
    pub fn after_weapon_shot(&self, mana: u32, now: u64) -> Option<Self> {
        if self.health == 0 || self.mana < mana || self.training_checkpoint.is_some() {
            return None;
        }
        let mut next = self.clone();
        next.mana -= mana;
        next.revision = next.revision.checked_add(1)?;
        if mana > 0
            && !self.drome_practice
            && let Some(training) = next.training.as_mut()
        {
            training.bank_mana(mana, now);
        }
        Some(next)
    }

    /// Crystal enchanting.lua:76-102: the whole stack pays mana and soul;
    /// mana spent banks through the same owner as an ordinary paid action.
    fn after_gem_enchanting(&self, count: u32, now: u64) -> Option<Self> {
        if !(1..=100).contains(&count) || self.soul < 2 * count {
            return None;
        }
        let mut next = self.after_weapon_shot(300 * count, now)?;
        next.soul -= 2 * count;
        Some(next)
    }

    /// Vitals/cooldown proof and the live successor with its ordinary pending mana bank.
    /// CastCostBinding projects vitals and cooldowns; training keeps its own checkpoint owner.
    pub fn prepare_gem_enchanting(
        &self,
        count: u32,
        now: u64,
    ) -> Option<(Self, crate::durability::spell_items_abi::CastCostBinding)> {
        let after = self.after_gem_enchanting(count, now)?;
        let mut payment = after.clone();
        payment.training = self.training.clone();
        let anchor = payment.payment_anchor_from(self)?;
        let cost =
            super::companion_lifecycle::familiar_cost_binding(self, &payment, &anchor).ok()?;
        Some((after, cost))
    }

    /// W2b: one resolved hit or use trains `family` by the tries `rule` derives from the hit
    /// streaks. Without owned training (no active formula, the production off switch) nothing
    /// trains. While a checkpoint is retained for replay (a save returned `Unknown`) the live
    /// training must stay its exact `before`, so the hits bank on the retained checkpoint and
    /// merge into the training with its receipt.
    ///
    /// SKILLS-0 §3.4: a level advance commits at once. When the banked tries reach a level the
    /// result says `checkpoint_due`, and the caller saves the training checkpoint in the same
    /// owner turn (`save_spell_training`), not at the cadence tick. The level is live only after
    /// that receipt (A13 §2).
    pub fn train_skill(
        &mut self,
        family: SkillFamily,
        now: u64,
        formula: &CompiledTrainingFormula,
        rule: impl FnOnce(&mut HitTrainingCounters) -> u64,
    ) -> Result<TrainedSkill, TrainingError> {
        if self.drome_practice {
            return Ok(TrainedSkill::default());
        }
        if let Some(retained) = self.training_checkpoint.as_mut() {
            let prepared = &mut retained.prepared;
            let base = prepared.after_with_post_checkpoint();
            let mut next = base.clone();
            let tries = rule(next.hits_mut());
            next.record_skill_tries(family, tries, now)?;
            let checkpoint_due = next.skill_level_due(formula, family)?;
            let mut post = prepared.post_checkpoint.unwrap_or(PostCheckpointTries {
                pending_skills: [0; 7],
                hits: base.hits,
                started_micros: now,
                last_micros: now,
            });
            let pending = &mut post.pending_skills[family.index()];
            *pending = pending.saturating_add(tries).min(MAX_BUILD_PROGRESS);
            post.hits = next.hits;
            post.last_micros = post.last_micros.max(now);
            prepared.post_checkpoint = Some(post);
            return Ok(TrainedSkill {
                tries,
                checkpoint_due,
            });
        }
        let Some(current) = self.training.as_ref() else {
            return Ok(TrainedSkill::default());
        };
        let mut next = current.clone();
        let tries = rule(next.hits_mut());
        next.record_skill_tries(family, tries, now)?;
        let checkpoint_due = next.skill_level_due(formula, family)?;
        self.training = Some(next);
        Ok(TrainedSkill {
            tries,
            checkpoint_due,
        })
    }
    /// After a replayed receipt merged the hits resolved meanwhile: whether the save must write
    /// them before it reports `Saved`. A level they reach is due at once (SKILLS-0 §3.4); a
    /// forced save (logout, shutdown) also writes tries that reach no level.
    pub fn training_successor_due(&self, formula: &CompiledTrainingFormula, force: bool) -> bool {
        self.training_checkpoint.is_none()
            && if force {
                self.has_training_to_flush()
            } else {
                self.training
                    .as_ref()
                    .is_some_and(|value| value.level_due(formula))
            }
    }
    pub fn training_checkpoint_due_at(
        &self,
        formula: &CompiledTrainingFormula,
        now: u64,
        force: bool,
    ) -> bool {
        self.training_checkpoint.is_some()
            || (self.has_training_to_flush()
                && (force
                    || self.training.as_ref().is_some_and(|training| {
                        training.level_due(formula)
                            || training.checkpoint_started_micros.is_some_and(|started| {
                                now.saturating_sub(started) >= CHECKPOINT_CADENCE_MICROS
                            })
                    })))
    }

    pub fn pending_training_checkpoint(&self) -> Option<&RetainedTrainingCheckpoint> {
        self.training_checkpoint.as_deref()
    }
    pub fn retain_training_checkpoint(
        &mut self,
        value: RetainedTrainingCheckpoint,
    ) -> Result<(), TrainingError> {
        if self.training_checkpoint.is_some()
            || self.training.as_ref() != Some(&value.prepared.before)
        {
            return Err(TrainingError::InvalidBuild);
        }
        self.training_checkpoint = Some(Box::new(value));
        Ok(())
    }
}

impl super::cast::PlayerSpellState {
    /// Move the receipt-qualified training fields into an already staged player
    /// successor, retaining all of its pre-applied combat effects. No allocation.
    pub fn rebind_staged_training(
        &mut self,
        before: &Self,
        anchor: &super::combat_batch::SpellAnchor,
        qualified_paid: Self,
    ) -> Result<(), TrainingError> {
        self.check_rebind_staged_training(before, anchor, &qualified_paid)?;
        self.install_rebind_staged_training(qualified_paid);
        Ok(())
    }

    /// The borrowing check of [`Self::rebind_staged_training`] (ARCH-SPELL-LOCK-2 §1.6).
    pub fn check_rebind_staged_training(
        &self,
        before: &Self,
        anchor: &super::combat_batch::SpellAnchor,
        qualified_paid: &Self,
    ) -> Result<(), TrainingError> {
        if !qualified_paid.paid_successor_of(before, anchor)
            || self.training != before.training
            || self.facts != before.facts
            || self.revision != anchor.next_revision
            || qualified_paid.training_payment.is_none()
        {
            return Err(TrainingError::InvalidBuild);
        }
        Ok(())
    }

    /// The infallible move, only after [`Self::check_rebind_staged_training`] passed.
    pub fn install_rebind_staged_training(&mut self, mut qualified_paid: Self) {
        self.facts.magic_level = qualified_paid.facts.magic_level;
        self.training = qualified_paid.training.take();
        self.training_payment = qualified_paid.training_payment.take();
    }
}

impl super::cast::PlayerSpellState {
    /// A definitely rolled-back attempt may refresh only the independently read
    /// root revision. The original occurrence and training successor are retained.
    pub fn refresh_training_checkpoint_revision(
        &mut self,
        expected: &RetainedTrainingCheckpoint,
        current: crate::durability::character_progression::CurrentCharacterGameplayFence,
    ) -> Result<(), TrainingError> {
        let retained = self
            .training_checkpoint
            .as_mut()
            .ok_or(TrainingError::InvalidBuild)?;
        let mut comparable = current;
        comparable.expected_character_revision = expected.fence.expected_character_revision;
        if retained.as_ref() != expected
            || comparable != expected.fence
            || current.expected_character_revision.get()
                <= expected.fence.expected_character_revision.get()
        {
            return Err(TrainingError::InvalidBuild);
        }
        retained.fence = current;
        Ok(())
    }

    /// #2193 Codex P1 4307264455: the store refused this exact retained checkpoint's fence
    /// before any write (`AuthorityRejected`, no receipt for its occurrence), so the session's
    /// connection, lease or scope generation moved after it was prepared. The checkpoint is
    /// re-fenced to the independently resolved current authority of the same Character and
    /// session; its occurrence, request and formula stay, so a later replay can never commit a
    /// second build. A fence that did not move, another Character or session, a lower revision
    /// or another retained checkpoint is refused and changes nothing.
    pub fn refence_uncommitted_training_checkpoint(
        &mut self,
        expected: &RetainedTrainingCheckpoint,
        current: crate::durability::character_progression::CurrentCharacterGameplayFence,
    ) -> Result<(), TrainingError> {
        let retained = self
            .training_checkpoint
            .as_mut()
            .ok_or(TrainingError::InvalidBuild)?;
        if retained.as_ref() != expected
            || current == expected.fence
            || current.character_id != expected.fence.character_id
            || current.game_session_id != expected.fence.game_session_id
            || current.expected_character_revision.get()
                < expected.fence.expected_character_revision.get()
        {
            return Err(TrainingError::InvalidBuild);
        }
        retained.fence = current;
        Ok(())
    }
}

mod first_vocation_vitals;

#[cfg(test)]
mod enchanting_tests {
    use super::super::cast::{CharacterCastFacts, PlayerSpellState};
    #[test]
    fn gem_enchanting_live_cost_scaled_and_refused_without_mutation() -> Result<(), &'static str> {
        use oteryn_gameplay_foundation::scheduled_events::{content_schedule, test_clock};
        let _clock = test_clock::set(content_schedule().clone(), 1_704_067_200);
        let mut state = PlayerSpellState::new(
            CharacterCastFacts {
                vocation: super::super::Vocation::Druid,
                level: 100,
                magic_level: 0,
                max_health: 185,
                max_mana: 30_000,
                max_soul: 200,
            },
            0,
            0,
        )
        .ok_or("state")?;
        state.training = Some(super::LiveManaTraining::from_owned_build(
            &crate::durability::character_build::DurableBuildState::new(
                "druid",
                (0, 0),
                [(10, 0); 7],
            )
            .map_err(|_| "build")?,
        ));
        for count in [1, 2, 100] {
            let (after, cost) = state.prepare_gem_enchanting(count, 1).ok_or("paid")?;
            assert_eq!(after.vitals().mana, 30_000 - 300 * count);
            assert_eq!(after.vitals().soul, 200 - 2 * count);
            assert_eq!(after.revision(), state.revision() + 1);
            assert_eq!(
                (cost.mana_after, cost.soul_after),
                (after.vitals().mana, after.vitals().soul)
            );
            assert_eq!(
                after.training.as_ref().ok_or("training")?.pending_mana(),
                u64::from(300 * count)
            );
        }
        for count in [0, 101, u32::MAX] {
            assert!(state.after_gem_enchanting(count, 1).is_none());
        }
        let mut poor = state.clone();
        poor.restore_saved_vitals(185, 599);
        assert!(poor.after_gem_enchanting(2, 1).is_none());
        poor.restore_saved_vitals(185, 30_000);
        poor.restore_bed_rest([3, 0, 0, 0], 1).ok_or("soul")?;
        assert!(poor.after_gem_enchanting(2, 1).is_none());
        poor.set_health_for_test(0);
        assert!(poor.after_gem_enchanting(1, 1).is_none());
        assert_eq!((state.vitals().mana, state.vitals().soul), (30_000, 200));
        Ok(())
    }
}
