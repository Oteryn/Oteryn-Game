//! Core part of `gameplay_transport::npc_command::reward_callbacks::offer_topic`, moved unchanged from `oteryn-gameplay-dispatch-npc`.

use super::Offer;

impl Offer {
    pub fn cyclops_service_message(text: &str) -> bool {
        let lower = text.to_ascii_lowercase();
        CYCLOPS_SERVICES
            .iter()
            .any(|word| super::crystal_keyword(&lower, word))
    }

    pub fn matches_topic(&self, current: u16) -> bool {
        self.exclude_topic != Some(current) && (self.any_topic || self.topic == current)
    }
}

pub const CYCLOPS_SERVICES: [&str; 8] = [
    "uth'lokr",
    "uth'kean",
    "za'ralator",
    "uth'prta",
    "soul orb",
    "melt",
    "gear whell",
    "amulet",
];
