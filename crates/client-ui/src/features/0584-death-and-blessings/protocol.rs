//! Read-only Character reports negotiated under capability 584.
use oteryn_client_runtime::{
    cyclopedia_character::blessings_dialog::COMMAND_TYPE_BLESSINGS_HOLDINGS,
    death_protection::{CAPABILITY_DEATH_AND_BLESSINGS_V1, COMMAND_TYPE_DEATH_REPORT_QUERY},
    raw_feature::FeatureCommand,
};

pub fn request_holdings() -> FeatureCommand {
    FeatureCommand {
        capability: CAPABILITY_DEATH_AND_BLESSINGS_V1,
        kind: COMMAND_TYPE_BLESSINGS_HOLDINGS,
        payload: Vec::new(),
    }
}

pub fn request_death_report() -> FeatureCommand {
    FeatureCommand {
        capability: CAPABILITY_DEATH_AND_BLESSINGS_V1,
        kind: COMMAND_TYPE_DEATH_REPORT_QUERY,
        payload: Vec::new(),
    }
}
