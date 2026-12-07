//! Dispatch wiring for the existing death pipeline and its qualified Open-PvP input.
use super::ComposedFreshAdmission;
#[cfg(unix)]
use super::analytics_spool::{Cause, Scope};
use crate::durability::character_build::BuildFormula;
use crate::durability::character_death::promotion::DeathPremiumOwner;
use crate::durability::character_death::{
    CharacterDeathOutcome, CharacterDeathRequest, CommittedCharacterDeath,
};
use crate::durability::character_progression::{
    CharacterProgressionError, CurrentCharacterGameplayFence,
};

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn settle_source_player_death<const N: usize>(
        &self,
        fence: CurrentCharacterGameplayFence,
        request: CharacterDeathRequest<N>,
        formula: Option<&dyn BuildFormula>,
        premium: Option<&dyn DeathPremiumOwner>,
    ) -> Result<CommittedCharacterDeath, CharacterProgressionError> {
        let permit = self
            .spell_lane_permit()
            .await
            .ok_or(CharacterProgressionError::AuthorityRejected)?;
        let root = self
            .runtime
            .lock()
            .await
            .content_pin()
            .server_artifact_digest();
        #[cfg(unix)]
        let cause = Cause::from_public(request.public_cause.as_ref());
        let outcome = self
            .root
            .settle_runtime_player_death_outcome(
                &self.revision_sequencer,
                self.character,
                self.holder,
                fence,
                request,
                formula,
                premium,
                Some(root),
            )
            .await?;
        #[cfg(unix)]
        if let (Some(spool), CharacterDeathOutcome::Committed(death)) =
            (&self.analytics_spool, &outcome)
        {
            spool.player_died(
                Scope {
                    world_id: death.death_cell.runtime_scope.world_id(),
                    channel_id: self.channel_id,
                    node_id: self.holder.fact().node_id(),
                },
                death.level_before,
                death.level_after,
                cause,
            );
        }
        let (CharacterDeathOutcome::Committed(death)
        | CharacterDeathOutcome::AlreadyCommitted(death)) = outcome;
        self.apply_player_death_items(&permit, fence, &death)
            .await?;
        Ok(death)
    }
}
