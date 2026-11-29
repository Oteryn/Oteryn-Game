use super::Panel;
use oteryn_client_runtime::{raw_feature::FeatureCommand, timed_item as wire};

pub fn inspect_item(target: std::num::NonZeroU64) -> Option<FeatureCommand> {
    let payload = wire::encode_timed_item_intent(wire::TimedItemIntent {
        action: wire::TimedAction::Inspect,
        target,
        expected_revision: 0,
        npc: None,
    })
    .ok()?;
    Some(FeatureCommand {
        capability: wire::CAPABILITY_TIMED_ITEM_V1,
        kind: wire::COMMAND_TYPE_TIMED_ITEM_INTENT,
        payload,
    })
}

pub fn request(panel: &mut Panel, kind: u32) -> bool {
    panel.begin(kind)
}
