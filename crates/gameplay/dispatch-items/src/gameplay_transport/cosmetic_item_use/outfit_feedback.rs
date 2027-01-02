//! Only an unmet outfit prerequisite carries this reason, never a missing recipe input.
use crate::durability::consume_transform::ConsumeTransformResult;
use oteryn_protocol_oteryn::world_object::UseDisposition;
use std::{collections::BTreeMap, sync::LazyLock};

pub(super) fn refusal(receipt: &ConsumeTransformResult) -> Option<&'static str> {
    static LINES: LazyLock<BTreeMap<u64, String>> = LazyLock::new(|| {
        // Malformed embedded content is a build error.
        #[allow(clippy::expect_used)]
        serde_json::from_str(include_str!(
            "../../../../../../content/quests/feedback/outfit-parts.json"
        ))
        .expect("invalid outfit part feedback")
    });
    if receipt.disposition != UseDisposition::RequirementNotMet {
        return None;
    }
    LINES
        .get(&receipt.effects.get("outfit_required")?.as_u64()?)
        .map(String::as_str)
}
