//! Core part of `gameplay_transport::player_death_items`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::channel_journal::Unsaved;
use super::owner_copy::Part;
use crate::durability::character_death::CommittedCharacterDeath;
use crate::durability::character_death::PlayerDeathOccurrence;
use crate::durability::character_progression::CharacterProgressionError;
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::durability::player_death_items::PlayerDeathAmuletCause;
use crate::durability::player_death_items::PlayerDeathDropCause;
use crate::durability::player_death_items::PlayerDeathItemError;
use crate::durability::player_death_items::PlayerDeathItemRequest;
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::gameplay_transport::AdmissionOwners;

impl AdmissionOwners<'_, '_, '_> {
    pub async fn resume_pending_player_death_items(
        &self,
        permit: &SpellLanePermit,
        fence: CurrentCharacterGameplayFence,
    ) -> Result<(), CharacterProgressionError> {
        if let Some(occurrence) = self
            .root
            .pending_player_death_item_occurrence(self.character, self.holder, fence)
            .await?
        {
            self.resume_player_death_items(permit, fence, occurrence)
                .await?;
        }
        Ok(())
    }

    pub async fn resume_player_death_items(
        &self,
        permit: &SpellLanePermit,
        fence: CurrentCharacterGameplayFence,
        occurrence: PlayerDeathOccurrence,
    ) -> Result<CommittedCharacterDeath, CharacterProgressionError> {
        let death = self
            .root
            .reconcile_character_death(self.character, occurrence)
            .await?
            .ok_or(CharacterProgressionError::InvalidInput)?;
        // An old receipt has no item obligation. History is never redrawn.
        if death.items.is_none() {
            return Ok(death);
        }
        self.apply_player_death_items(permit, fence, &death).await?;
        Ok(death)
    }

    pub async fn apply_player_death_items(
        &self,
        permit: &SpellLanePermit,
        fence: CurrentCharacterGameplayFence,
        death: &CommittedCharacterDeath,
    ) -> Result<(), CharacterProgressionError> {
        if death.character_id != fence.character_id {
            return Err(CharacterProgressionError::AuthorityRejected);
        }
        let Some(items) = &death.items else {
            return Ok(());
        };
        // The lost items and the amulet leave the worn slots and the backpack.
        let _writing = self
            .states
            .server_item_write(fence.game_session_id, Part::Worn, Unsaved::RefuseAny)
            .ok_or(CharacterProgressionError::Unavailable(
                crate::durability::DurabilityError::Unavailable,
            ))?;
        let _ground_change = super::loop_move::GroundChange(
            (!items.lost.is_empty()).then_some(&self.states.loop_ground),
        );
        for (item, burn) in items
            .lost
            .iter()
            .map(|id| (*id, false))
            .chain(items.amulet.iter().map(|id| (*id, true)))
        {
            let request = PlayerDeathItemRequest::selected(death, item, burn)
                .map_err(|_| CharacterProgressionError::InvalidInput)?;
            // Each item is its own transaction with its own receipt, so each gets its own turn.
            let result = self
                .root
                .with_own_background_operation(async {
                    if burn {
                        self.root
                            .commit_player_death_amulet(
                                permit,
                                self.character,
                                self.holder,
                                fence.item_fence(),
                                PlayerDeathAmuletCause {
                                    death_occurrence: *death.occurrence.as_bytes(),
                                    item_instance: item,
                                },
                                request,
                            )
                            .await
                    } else {
                        self.root
                            .commit_player_death_drop(
                                permit,
                                self.character,
                                self.holder,
                                fence.item_fence(),
                                PlayerDeathDropCause {
                                    death_occurrence: *death.occurrence.as_bytes(),
                                    item_instance: item,
                                },
                                request,
                            )
                            .await
                    }
                })
                .await;
            result.map_err(|error| {
                super::operator_event(&format!("player_death_item_workflow_failed reason={error}"));
                // Keep the immutable receipt and pending respawn. A retry resumes
                // the same causes; a terminal rejection is never skipped. A pass that was
                // refused keeps its reason: the caller waits for the holder and asks again.
                CharacterProgressionError::Unavailable(match error {
                    PlayerDeathItemError::Unavailable(error) => error,
                    _ => crate::durability::DurabilityError::Unavailable,
                })
            })?;
        }
        Ok(())
    }
}
