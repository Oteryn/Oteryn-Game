//! Core part of `gameplay_transport::npc_command::reward_callbacks::offer_topic`, moved unchanged from `oteryn-gameplay-dispatch-npc`.

use super::Offer;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SmithServices<'a> {
    pub cyclops_services: [&'a str; 8],
    pub always: [&'a str; 4],
    pub reply: &'a str,
    pub short_time: &'a str,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub static SMITH_SERVICES: std::sync::LazyLock<SmithServices<'static>> =
    std::sync::LazyLock::new(|| {
        serde_json::from_str(include_str!(
            "../../../../../../../content/npcs/cyclops-services.json"
        ))
        .expect("invalid cyclops-services content")
    });

#[test]
fn loads_smith_services() {
    assert!(
        SMITH_SERVICES
            .always
            .iter()
            .all(|word| SMITH_SERVICES.cyclops_services.contains(word))
    );
}

impl Offer {
    pub fn cyclops_service_message(text: &str) -> bool {
        let lower = text.to_ascii_lowercase();
        SMITH_SERVICES
            .cyclops_services
            .iter()
            .any(|word| super::crystal_keyword(&lower, word))
    }

    pub fn matches_topic(&self, current: u16) -> bool {
        self.exclude_topic != Some(current) && (self.any_topic || self.topic == current)
    }
}
