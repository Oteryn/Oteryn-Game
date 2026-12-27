//! The copied Soul War goal runs in the existing atomic pre-taint XP transaction.
use super::*;

pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::source_death::soul_war::SoulWarAction;

/// The settlement of a Soul War death, which reaches the admission.
pub(super) trait SoulWarActionSettlement {
    async fn execute(
        &self,
        owner: &ComposedFreshAdmission<'_, '_, '_>,
        permit: &crate::durability::spell_owner_commit::SpellLanePermit,
    ) -> Result<(), super::KillDrainError>;
    async fn refresh_after_release(&self, owner: &ComposedFreshAdmission<'_, '_, '_>);
}

impl SoulWarActionSettlement for SoulWarAction {
    async fn execute(
        &self,
        owner: &ComposedFreshAdmission<'_, '_, '_>,
        permit: &crate::durability::spell_owner_commit::SpellLanePermit,
    ) -> Result<(), super::KillDrainError> {
        let Some((entry, rates)) = &self.0.reward else {
            return Ok(());
        };
        if !super::super::kill_reward::prepare_source_boss_victory(owner, entry).await? {
            return Ok(());
        }
        let mut prepared = entry.clone();
        super::super::kill_reward::prepare_experience(owner, &mut prepared, *rates).await?;
        let settled = owner
            .settle_source_soul_war_experience(permit, &prepared, self)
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

    async fn refresh_after_release(&self, owner: &ComposedFreshAdmission<'_, '_, '_>) {
        for killer in &self.0.killers {
            owner.schedule_quest_refresh(killer.session);
        }
        for killer in &self.0.killers {
            owner.refresh_quest_session(killer.session, false).await;
        }
    }
}
