//! PROGRESSION-OWNER-1 (ARCH-PROGRESSION-SOURCE-0 §1.4-§1.5): the Character progression step
//! of one fresh admission. It decides, from current durable reads, whether the admitted
//! session holds a progression binding, and initializes the progression row of a new
//! Character with the binding's exact request.
//!
//! Depends only on the durable owners, so the PostgreSQL targets include it as it is.

use crate::domain::CharacterRevision;
use crate::domain::progression::{LevelUpVitalMaxima, calculate_level_up_vital_change};
use crate::durability::character_progression::{
    CommittedExperienceAward, CurrentCharacterGameplayFence, ExperienceCommitOutcome,
    ExperienceRewardOccurrence,
};

/// Prepared maxima replacement, never a vitals write or permission to install an actor.
/// Capacity has no admitted native source/unit yet and is deliberately absent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(
    dead_code,
    reason = "effect installation awaits the LOOP-PROGRESS-1 CP slot"
)]
pub struct LevelUpEffectPlan {
    pub occurrence: ExperienceRewardOccurrence,
    pub expected_before: CurrentCharacterGameplayFence,
    pub expected_after: CurrentCharacterGameplayFence,
    pub maxima_before: LevelUpVitalMaxima,
    pub maxima_after: LevelUpVitalMaxima,
    pub health_maximum_gain: u32,
    pub mana_maximum_gain: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(
    dead_code,
    reason = "effect installation awaits the LOOP-PROGRESS-1 CP slot"
)]
pub enum LevelUpPlanError {
    InvalidReceipt,
    BindingMismatch,
    FactsUnavailable,
    FactsMismatch,
}

/// Match the session, connection, lease and scope of the prepared work at the facts revision.
pub fn level_up_binding_matches(
    binding: CurrentCharacterGameplayFence,
    facts_revision: CharacterRevision,
    current: CurrentCharacterGameplayFence,
) -> bool {
    binding.item_fence() == current.item_fence()
        && facts_revision == current.expected_character_revision
}

/// Prepare only a newly acknowledged XP commit. Replay never emits another effect.
///
/// Both maxima inputs are data, not qualified sources or authority. The caller must retain
/// `before_maxima` and `before_fence` from the independently admitted actor immediately before
/// this award, and independently refresh `current_fence`. `after` must project the existing
/// native `load_character_cast_facts` result at its returned root revision, with unchanged
/// vocation/magic/soul. Never reconstruct these inputs from the receipt or candidate curves.
/// That private loader hookup belongs to the CP slot: this standalone-compatible preparation
/// neither loads nor independently qualifies vocation maxima.
///
/// Even a successful plan does not prove current liveness. The future installer must atomically
/// recheck session, lease, scope and Character revision against the expected binding. Current
/// pools, durable vitals, capacity, training and revision advancement retain their owners.
#[allow(
    dead_code,
    reason = "effect installation awaits the LOOP-PROGRESS-1 CP slot"
)]
pub fn plan_committed_experience_level_up(
    outcome: &ExperienceCommitOutcome,
    before_fence: CurrentCharacterGameplayFence,
    before_maxima: LevelUpVitalMaxima,
    current_fence: CurrentCharacterGameplayFence,
    after: Option<(CharacterRevision, LevelUpVitalMaxima)>,
) -> Result<Option<LevelUpEffectPlan>, LevelUpPlanError> {
    let Some(receipt) = fresh_level_up(outcome, before_fence, before_maxima, current_fence)? else {
        return Ok(None);
    };
    let (character_revision, maxima_after) = after.ok_or(LevelUpPlanError::FactsUnavailable)?;
    if character_revision != receipt.committed_character_revision
        || maxima_after.level != receipt.level_after
    {
        return Err(LevelUpPlanError::FactsMismatch);
    }
    let gains = calculate_level_up_vital_change(before_maxima, maxima_after)
        .map_err(|_| LevelUpPlanError::FactsMismatch)?;
    Ok(Some(LevelUpEffectPlan {
        occurrence: receipt.occurrence,
        expected_before: before_fence,
        expected_after: current_fence,
        maxima_before: before_maxima,
        maxima_after,
        health_maximum_gain: gains.health_maximum_gain,
        mana_maximum_gain: gains.mana_maximum_gain,
    }))
}

#[allow(
    dead_code,
    reason = "effect installation awaits the LOOP-PROGRESS-1 CP slot"
)]
pub fn fresh_level_up(
    outcome: &ExperienceCommitOutcome,
    before_fence: CurrentCharacterGameplayFence,
    before_maxima: LevelUpVitalMaxima,
    current_fence: CurrentCharacterGameplayFence,
) -> Result<Option<&CommittedExperienceAward>, LevelUpPlanError> {
    let ExperienceCommitOutcome::Committed(receipt) = outcome else {
        return Ok(None);
    };
    if receipt.level_before == 0
        || receipt.level_after < receipt.level_before
        || receipt.experience_before.get() < 0
        || receipt.experience_awarded.get() <= 0
        || receipt
            .experience_before
            .checked_add(receipt.experience_awarded)
            .ok()
            != Some(receipt.experience_after)
        || receipt.original_character_revision.get().checked_add(1)
            != Some(receipt.committed_character_revision.get())
    {
        return Err(LevelUpPlanError::InvalidReceipt);
    }
    if before_fence.character_id != receipt.character_id
        || before_fence.expected_character_revision != receipt.original_character_revision
        || !level_up_binding_matches(
            before_fence,
            receipt.committed_character_revision,
            current_fence,
        )
        || before_maxima.level != receipt.level_before
    {
        return Err(LevelUpPlanError::BindingMismatch);
    }
    Ok((receipt.level_after > receipt.level_before).then_some(receipt))
}
