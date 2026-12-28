//! Core part of `gameplay_transport::combat_occurrences`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::connection::AdmittedSession;
use crate::gameplay_transport::AdmissionOwners;
use oteryn_protocol_oteryn::character_info::PageRequest;
use oteryn_protocol_oteryn::cyclopedia_character::kill_credits;
use oteryn_protocol_oteryn::death_protection::DeathOccurrence;
use oteryn_protocol_oteryn::death_protection::DeathOccurrenceReply;

impl AdmissionOwners<'_, '_, '_> {
    pub async fn death_occurrence_wire(&self, admitted: AdmittedSession) -> Option<Vec<u8>> {
        let fence = super::death_protection::query_fence(admitted)?;
        let death = self
            .root
            .read_latest_character_death(self.character, self.holder, fence, false)
            .await
            .ok()?;
        DeathOccurrenceReply(death.map(|death| DeathOccurrence {
            occurrence: *death.receipt.occurrence.as_bytes(),
            final_blow: death.final_blow,
        }))
        .encode()
    }

    pub async fn player_kill_credits_wire(
        &self,
        admitted: AdmittedSession,
        page: PageRequest,
    ) -> Option<Vec<u8>> {
        let fence = super::death_protection::query_fence(admitted)?;
        let credits = self
            .root
            .read_player_kill_credits(self.character, self.holder, fence, page)
            .await
            .ok()?;
        kill_credits::encode_reply(&credits)
    }
}
