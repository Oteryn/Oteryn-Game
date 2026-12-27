//! Dispatch wiring for the existing death pipeline and its qualified Open-PvP input.
use super::ComposedFreshAdmission;
use super::analytics_spool::Cause;
use super::owner_copy::{Part, Whose};
use crate::durability::character_build::BuildFormula;
use crate::durability::character_death::promotion::DeathPremiumOwner;
use crate::durability::character_death::{
    CharacterDeathRequest, CommittedCharacterDeath, RuntimeDeathOutcome,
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
        // A death settles what the player was shown: experience, position and items. It waits for
        // that before it takes the lane, because a save may need the lane. A death that is not
        // settled yet is tried again by the next pass, so this one does not wait long.
        let item_fence = fence.item_fence();
        let _saved = match self.journal_of(&item_fence) {
            Some((journal, session)) => {
                let deadline = tokio::time::Instant::now()
                    + super::item_use::from_memory::SAVED_BEFORE_COMMAND;
                let ready = journal.commit_first(&[session], deadline).await;
                Some(ready.map_err(|_| {
                    CharacterProgressionError::Unavailable(
                        crate::durability::DurabilityError::Unavailable,
                    )
                })?)
            }
            None => None,
        };
        let permit = self
            .optional_spell_lane_permit()
            .await
            .ok_or(CharacterProgressionError::AuthorityRejected)?;
        let root = self
            .runtime
            .lock()
            .await
            .content_pin()
            .server_artifact_digest();
        // The settlement itself finds the killers whose blocks and skulls it writes.
        let copies = &self.states.owner_copies;
        let _victim = copies.writing(Whose::Session(fence.game_session_id), Part::All);
        let _killers = copies.writing(Whose::Everyone, Part::Pvp);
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
        let death = match outcome {
            RuntimeDeathOutcome::Committed {
                receipt,
                account_id,
            } => {
                self.observe_committed_death(fence, account_id, &receipt, cause);
                receipt
            }
            RuntimeDeathOutcome::AlreadyCommitted(receipt) => receipt,
        };
        self.apply_player_death_items(&permit, fence, &death)
            .await?;
        Ok(death)
    }
}
