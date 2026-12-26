//! Fresh House admission initializes Character data under its genuine Channel source.
//! No physical Channel position or House write authority is manufactured here.
use super::super::super::house_query::host::{
    AdmissionRefusal, AdmissionRetryBudget, AdmittedSession, ComposedFreshAdmission,
};
use super::super::super::house_query::host::{CastFactsLoad, load_character_cast_facts};

use oteryn_gameplay_dispatch_core::gameplay_transport::house_transfer::admission::source_progression::current_source;

#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_dispatch_core::gameplay_transport::house_transfer::admission::source_progression::recovery;

impl ComposedFreshAdmission<'_, '_, '_> {
    /// Run after the other genuine source participants. Quest XP/Wheel may
    /// change the root, so spell repair loads fresh facts after those owners.
    pub(super) async fn finish_house_source_quests(
        &self,
        source: &AdmittedSession,
        budget: &AdmissionRetryBudget<'_>,
    ) -> Result<(), AdmissionRefusal> {
        budget
            .retry_unavailable(async || current_source(self, source).await)
            .await?;
        self.admit_quest_session(source).await;
        let character = source
            .item_fence
            .ok_or(AdmissionRefusal::Unavailable)?
            .character_id;
        let loaded = budget
            .retry_unavailable(async || {
                current_source(self, source).await?;
                match load_character_cast_facts(self.root, self.character, character).await {
                    CastFactsLoad::Ready {
                        facts,
                        character_revision,
                    } => Ok(Some((facts, character_revision))),
                    CastFactsLoad::NoVocation { .. } => Ok(None),
                    CastFactsLoad::Unavailable => Err(AdmissionRefusal::Unavailable),
                }
            })
            .await?;
        let Some((facts, revision)) = loaded else {
            return Ok(());
        };
        budget
            .retry_unavailable(async || {
                current_source(self, source).await?;
                if self
                    .reconcile_automatic_spells(
                        character,
                        source.game_session_id,
                        revision,
                        facts.level,
                        facts.vocation,
                    )
                    .await
                {
                    Ok(())
                } else {
                    Err(AdmissionRefusal::Unavailable)
                }
            })
            .await
    }
}
