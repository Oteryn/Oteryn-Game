use oteryn_client_runtime::{
    combat::EntityRef,
    raw_feature::{FeatureCommand, live_status::*},
};

pub fn request(target: EntityRef) -> Option<FeatureCommand> {
    Some(FeatureCommand {
        capability: CAPABILITY_PLAYER_STATUS_V1,
        kind: COMMAND_TYPE_PLAYER_STATUS_QUERY,
        payload: encode_player_status_query(target)?.into(),
    })
}
