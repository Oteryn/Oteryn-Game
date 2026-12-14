use oteryn_client_runtime::raw_feature::{
    FeatureCommand,
    loop_training::{
        CAPABILITY_OFFLINE_TRAINING_CHOICE_V1, COMMAND_TYPE_OFFLINE_TRAINING_CHOOSE,
        COMMAND_TYPE_OFFLINE_TRAINING_SKILLS, OfflineTrainingSkill,
    },
};

pub fn compare() -> FeatureCommand {
    FeatureCommand {
        capability: CAPABILITY_OFFLINE_TRAINING_CHOICE_V1,
        kind: COMMAND_TYPE_OFFLINE_TRAINING_SKILLS,
        payload: Vec::new(),
    }
}

pub fn choose(skill: OfflineTrainingSkill) -> FeatureCommand {
    FeatureCommand {
        capability: CAPABILITY_OFFLINE_TRAINING_CHOICE_V1,
        kind: COMMAND_TYPE_OFFLINE_TRAINING_CHOOSE,
        payload: skill.encode().into(),
    }
}
