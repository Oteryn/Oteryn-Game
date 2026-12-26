//! Part of `gameplay_transport::combat_occurrences`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::gameplay_transport::host::{CombatHost, CombatOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::AdmittedSession;
use oteryn_protocol_oteryn::character_info::PageRequest;
use oteryn_protocol_oteryn::cyclopedia_character::kill_credits;
use oteryn_protocol_oteryn::death_protection::{DeathOccurrence, DeathOccurrenceReply};

impl<H: CombatHost> CombatOwner<'_, '_, '_, '_, H> {
    pub async fn death_occurrence_wire(&self, admitted: AdmittedSession) -> Option<Vec<u8>> {
        let fence =
            oteryn_gameplay_dispatch_core::gameplay_transport::death_protection::query_fence(
                admitted,
            )?;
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
        let fence =
            oteryn_gameplay_dispatch_core::gameplay_transport::death_protection::query_fence(
                admitted,
            )?;
        let credits = self
            .root
            .read_player_kill_credits(self.character, self.holder, fence, page)
            .await
            .ok()?;
        kill_credits::encode_reply(&credits)
    }
}
