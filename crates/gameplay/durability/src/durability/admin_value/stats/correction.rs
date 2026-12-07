use super::StatsSnapshot;
use crate::domain::progression::FiniteProgressionPolicy;
use crate::durability::DurabilityError;
use crate::durability::admin_value::{CharacterTarget, Error, LockedCharacter, Refusal};
use crate::durability::character_build::{BuildFormula, MAX_BUILD_LEVEL, MIN_SKILL_LEVEL};
use oteryn_gameplay_content::content::blessing_catalogue::BlessingCatalogue;
use oteryn_protocol_oteryn::actor_spell::{MAX_SOUL, MAX_VITAL_POOL};
use sqlx::types::Uuid;

mod write;
pub use write::{CorrectionAudit, PendingCorrection};

#[derive(Debug, Default)]
pub struct StatsPatch {
    pub progression: Option<(u32, i64)>,
    pub magic: Option<(i32, i64)>,
    pub skills: [Option<(i32, i64)>; 7],
    pub stamina_minutes: Option<u16>,
    pub blessings: Option<Vec<String>>,
    pub health: Option<i32>,
    pub mana: Option<i32>,
    pub capacity_centi_ounces: Option<u32>,
}

/// Caller resolves these from the pinned world bundle before entering the
/// database transaction. The planner compares their revisions to the owner.
pub struct CorrectionRules<'a, const N: usize> {
    pub progression: &'a FiniteProgressionPolicy<String, N>,
    pub formula: &'a dyn BuildFormula,
    pub blessings: &'a BlessingCatalogue,
}

#[derive(Debug, PartialEq, Eq)]
pub struct CorrectionPlan {
    target: CharacterTarget,
    before: StatsSnapshot,
    after: StatsSnapshot,
    before_vitals: (i32, i32),
    after_vitals: (i32, i32),
    before_capacity: u64,
    after_capacity: u64,
    formula_digest: [u8; 32],
}

impl CorrectionPlan {
    pub fn before(&self) -> &StatsSnapshot {
        &self.before
    }
    pub fn after(&self) -> &StatsSnapshot {
        &self.after
    }
    pub fn before_vitals(&self) -> (i32, i32) {
        self.before_vitals
    }
    pub fn after_vitals(&self) -> (i32, i32) {
        self.after_vitals
    }
    pub fn before_capacity(&self) -> u64 {
        self.before_capacity
    }
    pub fn after_capacity(&self) -> u64 {
        self.after_capacity
    }
}

impl LockedCharacter<'_, '_> {
    pub async fn plan_stats<const N: usize>(
        &mut self,
        expected_revision: &str,
        patch: &StatsPatch,
        rules: &CorrectionRules<'_, N>,
    ) -> Result<CorrectionPlan, Error> {
        let before = self.read_stats().await?;
        if before.character_revision != expected_revision {
            return Err(Error::Refused(Refusal::PreconditionFailed));
        }
        plan(self.target, before, patch, rules)
    }
}

fn plan<const N: usize>(
    target: CharacterTarget,
    before: StatsSnapshot,
    patch: &StatsPatch,
    rules: &CorrectionRules<'_, N>,
) -> Result<CorrectionPlan, Error> {
    let policy = rules.progression;
    let context = &policy.context;
    if before.profile_revision != context.profile
        || before.ruleset_revision != context.ruleset
        || before.content_revision != context.content
        || before.simulation_revision != context.simulation
        || before.evidence_revision != context.evidence
        || before.declaration_revision != context.declaration
        || before.policy_revision != policy.policy_revision
        || before.reward_revision != policy.reward_revision
        || rules.formula.content_revision() != before.content_revision
    {
        return Err(Error::Refused(Refusal::PreconditionFailed));
    }
    let mut after = before.clone();
    if let Some((level, experience)) = patch.progression {
        let projected = policy
            .thresholds
            .iter()
            .rev()
            .find(|threshold| threshold.minimum_experience.get() <= experience)
            .map(|threshold| threshold.level);
        if projected != Some(level) || experience >= policy.terminal_exclusive_experience.get() {
            return Err(Error::Refused(Refusal::PreconditionFailed));
        }
        after.level = i64::from(level);
        after.total_experience = experience;
    }
    if let Some(magic) = patch.magic {
        validate_family(rules.formula, &before.vocation, 0, magic)?;
        after.magic = magic;
    }
    for (index, value) in patch.skills.iter().enumerate() {
        if let Some(skill) = *value {
            validate_family(rules.formula, &before.vocation, index + 1, skill)?;
            after.skills[index] = skill;
        }
    }
    if let Some(minutes) = patch.stamina_minutes {
        if minutes > 2520 {
            return Err(Error::Refused(Refusal::InvalidInput));
        }
        after.stamina_minutes = i32::from(minutes);
    }
    if let Some(blessings) = &patch.blessings {
        if blessings.windows(2).any(|keys| keys[0] >= keys[1])
            || blessings.iter().any(|key| {
                !rules
                    .blessings
                    .blessings
                    .iter()
                    .any(|b| b.storage_key == *key)
            })
        {
            return Err(Error::Refused(Refusal::PreconditionFailed));
        }
        after.blessings.clone_from(blessings);
    }
    if let Some(capacity) = patch.capacity_centi_ounces {
        after.capacity_override = Some(capacity);
    }

    let before_maxima = max_vitals(&before)?;
    let before_vitals = before.saved_vitals.unwrap_or(before_maxima);
    let (max_health, max_mana) = max_vitals(&after)?;
    // Native admission applies temporary Wheel bonuses before capping saved pools.
    // An unrelated correction keeps saved pools intact. A lower permanent maximum
    // caps that pool, and explicit edits must fit the permanent maxima.
    let (default_health, default_mana) =
        before
            .saved_vitals
            .map_or((max_health, max_mana), |(health, mana)| {
                (
                    if max_health < before_maxima.0 {
                        health.min(max_health)
                    } else {
                        health
                    },
                    if max_mana < before_maxima.1 {
                        mana.min(max_mana)
                    } else {
                        mana
                    },
                )
            });
    if patch
        .health
        .is_some_and(|health| !(1..=max_health).contains(&health))
        || patch
            .mana
            .is_some_and(|mana| !(0..=max_mana).contains(&mana))
        || ((patch.health.is_some() || patch.mana.is_some()) && !before.position_saved)
    {
        return Err(Error::Refused(Refusal::PreconditionFailed));
    }
    let after_vitals = (
        patch.health.unwrap_or(default_health),
        patch.mana.unwrap_or(default_mana),
    );
    if before.position_saved
        && (after_vitals != (default_health, default_mana) || before.saved_vitals.is_some())
    {
        after.saved_vitals = Some(after_vitals);
    }
    let before_capacity = base_capacity(&before)?;
    let after_capacity = base_capacity(&after)?;
    if before == after {
        return Err(Error::Refused(Refusal::PreconditionFailed));
    }
    after.character_revision = before
        .character_revision
        .parse::<u64>()
        .ok()
        .and_then(|value| value.checked_add(1))
        .ok_or(Error::Refused(Refusal::PreconditionFailed))?
        .to_string();

    Ok(CorrectionPlan {
        target,
        before,
        after,
        before_vitals,
        after_vitals,
        before_capacity,
        after_capacity,
        formula_digest: rules.formula.digest(),
    })
}

fn validate_family(
    formula: &dyn BuildFormula,
    vocation: &str,
    family: usize,
    value: (i32, i64),
) -> Result<(), Error> {
    let (level, progress) = value;
    let floor = if family == 0 { 0 } else { MIN_SKILL_LEVEL };
    let level = u16::try_from(level).map_err(|_| Error::Refused(Refusal::InvalidInput))?;
    let progress = u64::try_from(progress).map_err(|_| Error::Refused(Refusal::InvalidInput))?;
    let required = |level| formula.required(vocation, family, level);
    if !(floor..=MAX_BUILD_LEVEL).contains(&level)
        || (floor.saturating_add(1)..=level).any(|level| required(level).is_none())
        || (level < MAX_BUILD_LEVEL && required(level + 1).is_some_and(|cost| progress >= cost))
    {
        return Err(Error::Refused(Refusal::PreconditionFailed));
    }
    Ok(())
}

fn max_vitals(snapshot: &StatsSnapshot) -> Result<(i32, i32), Error> {
    let level = u32::try_from(snapshot.level)
        .map_err(|_| Error::ReadFailed(DurabilityError::InvalidStoredState))?;
    let (health, mana, _) = oteryn_gameplay_characters::vitals::maxima(
        &snapshot.vocation,
        level,
        MAX_VITAL_POOL,
        MAX_SOUL,
    )
    .ok_or(Error::Refused(Refusal::PreconditionFailed))?;
    Ok((health as i32, mana as i32))
}

fn base_capacity(snapshot: &StatsSnapshot) -> Result<u64, Error> {
    if let Some(capacity) = snapshot.capacity_override {
        return Ok(u64::from(capacity));
    }
    let level = u32::try_from(snapshot.level)
        .map_err(|_| Error::ReadFailed(DurabilityError::InvalidStoredState))?;
    oteryn_gameplay_items::item_capacity::project_global_capacity_centi_oz(
        level,
        &snapshot.vocation,
    )
    .map_err(|_| Error::Refused(Refusal::PreconditionFailed))
}
