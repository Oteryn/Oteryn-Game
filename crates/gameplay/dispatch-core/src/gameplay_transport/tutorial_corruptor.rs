//! Core part of `gameplay_transport::tutorial_corruptor`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;
use crate::domain::loot_data::LootDefinitionRef;
use crate::domain::loot_data::LootEntryDetails;
use crate::domain::loot_data::LootTableDefinition;
use crate::domain::loot_data::LootTableEntry;
use crate::durability::DurabilityError;
use crate::durability::character_progression::CharacterProgressionError;
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::durability::tutorial_corruptor::TutorialCorruptorClaim;

oteryn_gameplay_domain::content_profile!(include_str!("../../../../../content/creatures/tutorial-guarantee.json"),
    corruptor: Key,
);

impl AdmissionOwners<'_, '_, '_> {
    pub async fn tutorial_corruptor_table(
        &self,
        fence: CurrentCharacterGameplayFence,
        entry: &kill_reward::PendingKillSettlement,
        mut table: LootTableDefinition,
    ) -> Result<(LootTableDefinition, Option<TutorialCorruptorClaim>), DurabilityError> {
        if entry.creature != PROFILE.corruptor
            || entry.facts.top_damage_character.as_bytes() != fence.character_id.as_bytes()
            || !self.tutorial_enabled().await
        {
            return Ok((table, None));
        }
        let Some(claim) = self
            .root
            .prepare_tutorial_corruptor(self.character, self.holder, fence, entry.facts.death)
            .await
            .map_err(|error| match error {
                CharacterProgressionError::Unavailable(error) => error,
                _ => DurabilityError::CommitRejected,
            })?
        else {
            return Ok((table, None));
        };
        let definitions = {
            let runtime = self.runtime.lock().await;
            let index = item_ref_admission::pinned_index(&runtime, self.active_generation)
                .ok_or(DurabilityError::Unavailable)?;
            claim
                .items()
                .iter()
                .map(|id| {
                    let key = format!("oteryn:item.tibia.i{id}");
                    let revision = index.revision(&key).ok_or(DurabilityError::Unavailable)?;
                    Ok(LootDefinitionRef::new("Item", key, revision))
                })
                .collect::<Result<Vec<_>, DurabilityError>>()?
        };
        // Requeues and historical recapture share this cell for the exact retained
        // corpse. Freeze ordinary stamina/event/duplex results before any MINT.
        table = entry.tutorial_loot.get_or_init(|| table).clone();
        let first = source_draw_count(&table.entries).ok_or(DurabilityError::Unavailable)?;
        let claim = claim
            .bind_draw_ordinals(first)
            .ok_or(DurabilityError::Unavailable)?;
        // Append after all ordinary transforms. The DailyBoosted prefix remains
        // ordinary loot, and each guarantee has its own source ordinal.
        table
            .entries
            .extend(definitions.into_iter().map(guaranteed_entry));
        Ok((table, Some(claim)))
    }
}

fn source_draw_count(entries: &[LootTableEntry]) -> Option<u32> {
    entries.iter().try_fold(0_u32, |count, entry| {
        count
            .checked_add(1)?
            .checked_add(source_draw_count(&entry.details.children)?)
    })
}

pub fn guaranteed_entry(item: LootDefinitionRef) -> LootTableEntry {
    LootTableEntry {
        item,
        min_count: 1,
        max_count: 1,
        probability_ppm: Some(1_000_000),
        // Ordinary rolls below 100% apply a 95..=105% dynamic factor.
        // Existing rated chances allow 2M: 2M * 95% exceeds every 0..1M draw.
        details: LootEntryDetails {
            rated_probability_ppm: Some(2_000_000),
            ..Default::default()
        },
    }
}
