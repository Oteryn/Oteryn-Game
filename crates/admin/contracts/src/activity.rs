use crate::{Completeness, Decimal, Grain, Watermark, WireError};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ActivityMetric {
    CcuPeak,
    Dau,
    PlayersOnline,
    QueueDrops,
    SessionLength,
}

impl ActivityMetric {
    pub const ALL: [Self; 5] = [
        Self::CcuPeak,
        Self::Dau,
        Self::PlayersOnline,
        Self::QueueDrops,
        Self::SessionLength,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::CcuPeak => "ccu_peak",
            Self::Dau => "dau",
            Self::PlayersOnline => "players_online",
            Self::QueueDrops => "queue_drops",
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
    pub value: Option<Decimal>,
    pub samples: Option<Decimal>,
    pub length_bins: Option<[Decimal; 5]>,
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

#[cfg(test)]
mod tests {
    use crate::{Operation, OperationResult, WireError, activity_schemas, schemas};
    use serde_json::json;
    use std::{fs, path::Path};

    #[test]
    fn activity_v2_is_versioned_and_frozen_economy_still_decodes() -> Result<(), WireError> {
        let op = Operation::AnalyticsQuery;
        let activity = json!({
            "query_id": "dau", "params": {}, "from": "2026-01-01T00:00:00Z",
            "to": "2026-01-02T00:00:00Z", "grain": "day"
        });
        let economy = json!({
            "query_id": "gold_supply", "params": {}, "from": "2026-01-01T00:00:00Z",
            "to": "2026-01-02T00:00:00Z", "grain": "day"
        });
        op.validate_versioned_params(2, &activity)?;
        assert!(op.validate_versioned_params(1, &activity).is_err());
        op.validate_versioned_params(1, &economy)?;
        assert!(op.validate_versioned_params(2, &economy).is_err());

        let mut result = json!({
            "context": {"world_id": "00000000-0000-7000-8000-000000000001"},
            "query_id": "dau", "filters": activity, "metric_revision":"activity-utc-day-distinct-epoch-accounts-v1",
            "watermark": null, "completeness": "PARTIAL", "rows": []
        });
        op.validate_versioned_result(2, &result)?;
        assert!(op.validate_versioned_result(1, &result).is_err());
        assert!(matches!(
            serde_json::from_value::<OperationResult>(result.clone())?,
            OperationResult::ActivityQuery(_)
        ));

        result["rows"] = json!([{"bucket":"2026-01-01T00:00:00Z", "value":"01", "samples":null, "length_bins":null}]);
        assert!(op.validate_versioned_result(2, &result).is_err());
        let root =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../docs/contracts/admin-control");
        for (name, schema) in activity_schemas()? {
            let file = root.join("activity-v2").join(name);
            if std::env::var_os("UPDATE_ADMIN_GOLDENS").is_some() {
                fs::write(&file, &schema)?;
            }
            assert_eq!(fs::read_to_string(file)?, schema);
        }
        assert_eq!(
            fs::read_to_string(root.join("v1/result.schema.json"))?,
            schemas()?["result.schema.json"]
        );
        Ok(())
    }
}
