//! C20b: drive receipt-selected one-item operations before any player respawn.
use super::ComposedFreshAdmission;
use crate::durability::character_death::CommittedCharacterDeath;
use crate::durability::character_progression::{
    CharacterProgressionError, CurrentCharacterGameplayFence,
};
use crate::durability::spell_owner_commit::SpellLanePermit;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn resume_pending_player_death_items(
        &self,
        permit: &SpellLanePermit,
        fence: CurrentCharacterGameplayFence,
    ) -> Result<(), CharacterProgressionError> {
        self.owners
            .resume_pending_player_death_items(permit, fence)
            .await
    }

    pub(super) async fn resume_pending_entry_death_items(
        &self,
        fence: CurrentCharacterGameplayFence,
    ) -> Result<Option<CommittedCharacterDeath>, CharacterProgressionError> {
        if let Some(occurrence) = self
            .root
            .pending_player_death_item_occurrence(self.character, self.holder, fence)
            .await?
        {
            let death = self
                .root
                .reconcile_character_death(self.character, occurrence)
                .await?
                .ok_or(CharacterProgressionError::InvalidInput)?;
            if death.items.is_some() {
                let permit = self
                    .optional_spell_lane_permit()
                    .await
                    .ok_or(CharacterProgressionError::InvalidInput)?;
                self.apply_player_death_items(&permit, fence, &death)
                    .await?;
            }
            return Ok(Some(death));
        }
        Ok(None)
    }

    pub(super) async fn apply_player_death_items(
        &self,
        permit: &SpellLanePermit,
        fence: CurrentCharacterGameplayFence,
        death: &CommittedCharacterDeath,
    ) -> Result<(), CharacterProgressionError> {
        self.owners
            .apply_player_death_items(permit, fence, death)
            .await
    }
}
