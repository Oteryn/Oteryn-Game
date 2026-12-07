use crate::{Completeness, Grain, Watermark, WireError};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ActivityMetric {
    CcuPeak,
    Dau,
    PlayersOnline,
    SessionLength,
}

impl ActivityMetric {
    pub const ALL: [Self; 4] = [
        Self::CcuPeak,
        Self::Dau,
        Self::PlayersOnline,
        Self::SessionLength,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::CcuPeak => "ccu_peak",
            Self::Dau => "dau",
            Self::PlayersOnline => "players_online",
            Self::SessionLength => "session_length",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ActivityFilters {}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ActivityQuery {
    pub query_id: ActivityMetric,
    pub params: ActivityFilters,
    pub from: String,
    pub to: String,
    pub grain: Grain,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ActivityPoint {
    pub bucket: String,
    pub value: Option<String>,
    pub samples: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ActivityResult {
    pub context: ActivityContext,
    pub filters: ActivityQuery,
    pub query_id: ActivityMetric,
    pub rows: Vec<ActivityPoint>,
    pub metric_revision: String,
    pub watermark: Watermark,
    pub completeness: Completeness,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ActivityContext {
    pub world_id: String,
}

pub fn activity_schemas() -> Result<std::collections::BTreeMap<String, String>, WireError> {
    let mut schemas = std::collections::BTreeMap::new();
    crate::schema::insert_pair::<ActivityQuery, ActivityResult>(
        &mut schemas,
        "analytics.query.v2",
    )?;
    Ok(schemas)
}
