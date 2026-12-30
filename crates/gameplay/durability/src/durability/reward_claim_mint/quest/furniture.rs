//! A staged grant replaces the completion kit for the entire quest.
use super::{DurabilityError, RewardCallback};
use std::sync::OnceLock;

#[derive(serde::Deserialize)]
struct Grant {
    quest: String,
    transitions: Vec<String>,
    target: u32,
}

pub(super) fn target(callback: &RewardCallback) -> Result<Option<u32>, DurabilityError> {
    static GRANTS: OnceLock<Option<Vec<Grant>>> = OnceLock::new();
    let grants = GRANTS
        .get_or_init(|| {
            serde_json::from_str(include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../../content/quests/furniture-grants.json"
            )))
            .ok()
        })
        .as_ref()
        .ok_or(DurabilityError::InvalidStoredState)?;
    if let Some(grant) = grants.iter().find(|g| g.quest == callback.quest) {
        return Ok(grant
            .transitions
            .contains(&callback.key)
            .then_some(grant.target));
    }
    if callback.completes {
        crate::durability::consume_transform::completion_kit(&callback.quest)
    } else {
        Ok(None)
    }
}
