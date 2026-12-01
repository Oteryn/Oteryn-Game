//! Source offers can explicitly restart a prompt from any conversation topic.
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

pub const CYCLOPS: &str = "oteryn:npc.a_sweaty_cyclops";

const CYCLOPS_SERVICES: [&str; 8] = [
    "uth'lokr",
    "uth'kean",
    "za'ralator",
    "uth'prta",
    "soul orb",
    "melt",
    "gear whell",
    "amulet",
];

/// Crystal checks the unlocked smithing branches before the amulet service.
pub fn keyword(text: &str, unlocked: bool) -> &str {
    CYCLOPS_SERVICES
        .into_iter()
        .find(|word| {
            (unlocked || matches!(*word, "uth'lokr" | "melt" | "gear whell" | "amulet"))
                && super::crystal_keyword(text, word)
        })
        .unwrap_or(text)
}

pub fn waiting_reply(remaining: i64) -> String {
    let mut parts = Vec::new();
    for (value, unit) in [
        (remaining / 3600, "hour"),
        (remaining % 3600 / 60, "minute"),
    ] {
        if value > 0 {
            let plural = if value == 1 { "" } else { "s" };
            parts.push(format!("{value} {unit}{plural}"));
        }
    }
    let time = if parts.is_empty() {
        "less than a minute".into()
    } else {
        parts.join(" and ")
    };
    format!("Big Ben still hammering! Come back in {time}!")
}
