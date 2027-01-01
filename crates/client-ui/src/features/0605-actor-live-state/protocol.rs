use oteryn_client_runtime::raw_feature::{FeatureCommand, live_status::*};

pub fn follow_request() -> FeatureCommand {
    request(COMMAND_TYPE_FOLLOW_STATE)
}

pub fn shield_request() -> FeatureCommand {
    FeatureCommand {
        payload: MANA_SHIELD_WITH_MAXIMUM.to_vec(),
        ..request(COMMAND_TYPE_MANA_SHIELD_REMAINING)
    }
}

fn request(kind: u32) -> FeatureCommand {
    FeatureCommand {
        capability: CAPABILITY_ACTOR_LIVE_STATE_V1,
        kind,
        payload: Vec::new(),
    }
}
