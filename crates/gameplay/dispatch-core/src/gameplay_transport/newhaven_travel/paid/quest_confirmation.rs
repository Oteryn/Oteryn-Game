//! Core part of `gameplay_transport::newhaven_travel::paid::quest_confirmation`, moved unchanged from `oteryn-gameplay-dispatch-npc`.

use super::*;
use oteryn_protocol_oteryn::npc_service::TRAVEL_CONFIRMATION_TIMEOUT_SECONDS;

impl Prompt {
    pub fn matches_source_confirmation(&self, lowercase: &str) -> bool {
        if self.route.service == "oteryn:service.travel.harlow" {
            return lowercase.contains("yes")
                && !(self.introduce_passage && lowercase.contains("no"));
        }
        super::contains_whole_keyword(lowercase, "yes")
            && (self.route.postman_tour_passage().is_some()
                || (self.route.service == "oteryn:service.travel.eremo"
                    && self.route.route.key == "cormaya"))
    }

    pub fn is_live(&self, now: u64) -> bool {
        now.checked_sub(self.opened)
            .is_some_and(|age| age <= u64::from(TRAVEL_CONFIRMATION_TIMEOUT_SECONDS) * 1_000_000)
    }

    pub fn matches_confirmation(
        &self,
        npc: EntityRef,
        context: &(u64, u64, String),
        fence: crate::durability::item_transfer::CurrentCharacterItemFence,
        now: u64,
    ) -> bool {
        self.npc == npc && self.context == *context && self.fence == fence && self.is_live(now)
    }
}
