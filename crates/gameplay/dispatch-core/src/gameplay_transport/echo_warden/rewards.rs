//! Core part of `gameplay_transport::echo_warden::rewards`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::super::operator_event;
use crate::combat::CapturedRewardPrincipal;
use crate::durability::DurabilityError;
use crate::durability::bestiary_progress::BestiaryKillOccurrence;
use crate::durability::character_authority::CharacterAuthorityError;
use crate::durability::character_progression::CharacterProgressionError;
use crate::gameplay_transport::AdmissionOwners;

#[derive(Debug, Clone)]
pub struct EchoDeathReward {
    pub stars: u8,
    pub recipients: Vec<CapturedRewardPrincipal>,
}

impl AdmissionOwners<'_, '_, '_> {
    /// Returns the unavailable owner's error so the original kill is retried with
    /// its unchanged occurrence. Every successful recipient is independently replay-safe.
    pub async fn credit_echo_warden_death(
        &self,
        entry: &super::super::kill_reward::PendingKillSettlement,
    ) -> Result<(), DurabilityError> {
        let Some(reward) = &entry.echo else {
            return Ok(());
        };
        let Ok(occurrence) = BestiaryKillOccurrence::from_bytes(entry.facts.occurrence) else {
            operator_event("echo_warden_reward_invalid_occurrence");
            return Ok(());
        };
        for recipient in &reward.recipients {
            let Some(mut fence) = self.current_quest_fence_durable(recipient.session).await? else {
                continue;
            };
            if fence.character_id.as_bytes() != recipient.character.as_bytes()
                || fence.character_lease_generation != recipient.lease_generation
            {
                continue;
            }
            let mut slot = self.revision_sequencer.acquire(fence.character_id).await;
            let revision =
                slot.cursor(self.root, self.character)
                    .await
                    .map_err(|error| match error {
                        CharacterAuthorityError::Unavailable(error) => error,
                        _ => DurabilityError::CommitRejected,
                    })?;
            fence.expected_character_revision = revision;
            match self
                .root
                .credit_echo_warden_kill(
                    self.character,
                    self.holder,
                    fence,
                    occurrence,
                    &entry.creature,
                    reward.stars,
                )
                .await
            {
                Ok(outcome) => {
                    if outcome.first_species && !outcome.replayed {
                        self.states.server_messages.send_leader_monster_killed(
                            recipient.session,
                            fence.connection_generation.get(),
                            &entry.creature,
                            outcome.points,
                        );
                    }
                }
                Err(CharacterProgressionError::Unavailable(error)) => return Err(error),
                Err(error) => operator_event(&format!(
                    "echo_warden_reward_refused creature={} reason={error:?}",
                    entry.creature,
                )),
            }
        }
        Ok(())
    }
}
