//! The copied Soul War goal runs in the existing atomic pre-taint XP transaction.
use super::*;

pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::source_death::soul_war::SoulWarAction;

pub(super) async fn execute(
    soul_war: &SoulWarAction,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    permit: &crate::durability::spell_owner_commit::SpellLanePermit,
) -> Result<(), super::KillDrainError> {
    let Some((entry, rates)) = &soul_war.0.reward else {
        return Ok(());
    };
    if !super::super::kill_reward::prepare_source_boss_victory(owner, entry).await? {
        return Ok(());
    }
    let mut prepared = entry.clone();
    super::super::kill_reward::prepare_experience(owner, &mut prepared, *rates).await?;
    let settled = owner
        .settle_source_soul_war_experience(permit, &prepared, soul_war)
        .await?;
    if let Err(crate::combat::CombatDeathRewardXpError::Progression(error)) = settled.xp {
        return Err(error.into());
    }
    owner
        .states
        .level_refresh
        .mark(settled.leveled.iter().copied());
    owner.states.title_refresh.mark(settled.leveled);
    if let Ok(xp) = &settled.xp {
        owner
            .states
            .soul_kills
            .mark(super::super::soul_kill_live::soul_hook(xp));
    }
    Ok(())
}

pub(super) async fn refresh_after_release(
    soul_war: &SoulWarAction,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
) {
    for killer in &soul_war.0.killers {
        owner.schedule_quest_refresh(killer.session);
    }
    for killer in &soul_war.0.killers {
        owner.refresh_quest_session(killer.session, false).await;
    }
}
