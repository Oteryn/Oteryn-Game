//! Plain corpse USE bindings and admission for personal quest materials.

use std::sync::OnceLock;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CorpseReward {
    pub creature: String,
    pub claim: String,
    pub item: String,
    pub message: String,
}

pub fn corpse_reward(key: &str) -> Option<&'static CorpseReward> {
    static REWARDS: OnceLock<Option<std::collections::BTreeMap<String, CorpseReward>>> =
        OnceLock::new();
    REWARDS
        .get_or_init(|| {
            serde_json::from_str(include_str!(
                "../../../../../../content/quests/fathers-burden-corpse-rewards.json"
            ))
            .ok()
        })
        .as_ref()?
        .get(key)
}
