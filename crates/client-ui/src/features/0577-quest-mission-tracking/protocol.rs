use oteryn_client_runtime::{quest_log::*, raw_feature::FeatureCommand};

pub fn request(
    state: &QuestState,
    pairs: &[TrackedMission],
) -> Result<FeatureCommand, QuestRefusal> {
    if !state.mission_tracking {
        return Err(QuestRefusal::CapabilityNotSelected);
    }
    let payload = encode_quest_mission_track(pairs).map_err(|error| match error {
        QuestLogWireError::Malformed => QuestRefusal::Malformed,
        QuestLogWireError::LimitExceeded => QuestRefusal::LimitExceeded,
    })?;
    Ok(FeatureCommand {
        capability: CAPABILITY_QUEST_MISSION_TRACKING_V1,
        kind: COMMAND_TYPE_QUEST_MISSION_TRACK,
        payload,
    })
}
