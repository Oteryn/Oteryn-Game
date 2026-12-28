//! Core part of `gameplay_transport::newhaven_travel::paid::quest_confirmation`, moved unchanged from `oteryn-gameplay-dispatch-npc`.

use super::*;
use oteryn_protocol_oteryn::npc_service::TRAVEL_CONFIRMATION_TIMEOUT_SECONDS;

impl Prompt {
    pub fn matches_source_confirmation(&self, lowercase: &str) -> bool {
        if self.route.service == TRAVEL_PROMPTS.harlow {
            return lowercase.contains("yes")
                && !(self.introduce_passage && lowercase.contains("no"));
        }
        super::contains_whole_keyword(lowercase, "yes")
            && (self.route.postman_tour_passage().is_some()
                || (self.route.service == TRAVEL_PROMPTS.eremo
                    && self.route.route.key == TRAVEL_PROMPTS.destination))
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

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct TravelPrompts<'a> {
    harlow: &'a str,
    eremo: &'a str,
    destination: &'a str,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
static TRAVEL_PROMPTS: std::sync::LazyLock<TravelPrompts<'static>> =
    std::sync::LazyLock::new(|| {
        serde_json::from_str(include_str!(
            "../../../../../../../content/npcs/travel-confirmation.json"
        ))
        .expect("invalid travel-confirmation content")
    });

#[test]
fn loads_travel_prompts() {
    assert!(TRAVEL_PROMPTS.harlow != TRAVEL_PROMPTS.eremo);
}
