//! Optional chest copy, selected only after the authoritative reward decision.
use oteryn_gameplay_quests::quest::QuestRefusal;
use std::{collections::BTreeMap, sync::LazyLock};

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Messages {
    pub empty: String,
    pub found: Option<String>,
    full: Option<String>,
    heavy: Option<String>,
}

pub fn messages(key: &str) -> Option<&'static Messages> {
    static LINES: LazyLock<BTreeMap<String, Messages>> = LazyLock::new(|| {
        // Malformed embedded content is a build error.
        #[allow(clippy::expect_used)]
        serde_json::from_str(include_str!(
            "../../../../../../content/quests/feedback/chests.json"
        ))
        .expect("invalid chest feedback")
    });
    LINES.get(key)
}

pub fn refusal(key: &str, reason: &QuestRefusal) -> Option<&'static str> {
    let lines = messages(key)?;
    match reason {
        QuestRefusal::RewardInventoryFull => lines.full.as_deref(),
        QuestRefusal::RewardTooHeavy => lines.heavy.as_deref(),
        QuestRefusal::StageMismatch => Some(&lines.empty),
        _ => None,
    }
}

#[test]
fn chest_feedback_is_populated() {
    assert!(messages("oteryn:quest-callback/qc-rapier-chest").is_some());
}
