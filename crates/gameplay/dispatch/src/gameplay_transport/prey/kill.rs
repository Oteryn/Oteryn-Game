//! PREY-DIFF: one receipt-fenced measurement descendant of the existing kill queue.
use super::*;
use crate::combat::{CombatDeathRewardLootError, CommittedCorpseLoot};
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::durability::character_revision_sequencer::RevisionSlot;
use crate::durability::prey::loot_value;
use crate::gameplay_transport::kill_reward::PendingKillSettlement;
use sha2::{Digest, Sha256};

impl ComposedFreshAdmission<'_, '_, '_> {
    /// Called while the kill owner still holds its spell lane and Character revision
    /// slot. Every Prey selection drains that queue first, so a delayed receipt
    /// cannot be charged to a successor selection.
    pub(in crate::gameplay_transport) async fn credit_prey_kill(
        &self,
        entry: &PendingKillSettlement,
        loot: Option<&Result<Option<CommittedCorpseLoot>, CombatDeathRewardLootError>>,
        revision: &mut RevisionSlot,
        fence: CurrentCharacterGameplayFence,
    ) -> Result<(), Error> {
        let Some(mut checkpoint) = entry.prey_checkpoint.clone() else {
            return Ok(());
        };
        let Some(catalogue) = self.prey_catalogue() else {
            return Err(Error::Unavailable(DurabilityError::Unavailable));
        };
        let corpse = match loot {
            Some(Ok(Some(committed))) => Some(&committed.corpse),
            Some(Err(CombatDeathRewardLootError::Mint(_, corpse))) => Some(corpse),
            Some(Ok(None)) | Some(Err(_)) | None => None,
        };
        let prices = &catalogue.rules().npc_sell_prices;
        checkpoint.loot_gold = if let Some(recorded) = entry.recorded_corpse() {
            let loot = recorded.committed_loot.iter();
            let items = loot.map(|(_, item, count)| (item.production_key.as_str(), *count));
            loot_value(items, prices)?
        } else if let Some(corpse) = corpse {
            self.root
                .read_prey_committed_loot_value(self.character, fence.character_id, corpse, prices)
                .await?
        } else {
            0
        };
        let expected_character_revision = revision
            .cursor(self.root, self.character)
            .await
            .map_err(|error| match error {
                crate::durability::character_authority::CharacterAuthorityError::Unavailable(
                    error,
                ) => Error::Unavailable(error),
                _ => Error::AuthorityRejected,
            })?;
        let fence = CurrentCharacterGameplayFence {
            expected_character_revision,
            ..fence
        };
        let outcome = self
            .root
            .commit_prey_command(
                self.character,
                self.holder,
                fence,
                kill_occurrence(entry.facts.occurrence),
                PreyMutation::Checkpoint(vec![checkpoint]),
                &catalogue,
                None,
                &Premium(self.premium_coordinator),
            )
            .await;
        revision.observe_loop_training();
        if outcome.map_err(Error::from)?.0.status == 0 {
            Ok(())
        } else {
            Err(Error::AuthorityRejected)
        }
    }
}

fn kill_occurrence(death: [u8; 16]) -> [u8; 16] {
    let mut digest = Sha256::new();
    digest.update(b"oteryn:prey:kill:v1\0");
    digest.update(death);
    let mut occurrence = [0; 16];
    occurrence.copy_from_slice(&digest.finalize()[..16]);
    occurrence[6] = (occurrence[6] & 15) | 0x70;
    occurrence[8] = (occurrence[8] & 63) | 0x80;
    occurrence
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    #[test]
    fn prey_kill_measurement_has_stable_separate_receipt_identity() {
        let first = super::kill_occurrence([1; 16]);
        assert_eq!(first, super::kill_occurrence([1; 16]));
        assert_ne!(first, super::kill_occurrence([2; 16]));
        assert_ne!(first, [1; 16]);
        assert_eq!(first[6] >> 4, 7);
    }
}
