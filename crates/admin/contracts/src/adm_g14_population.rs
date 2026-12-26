use super::{Completeness, Decimal, EconomyContext, HouseGrain, Watermark};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub const LEVEL_DISTRIBUTION: &str = "level_distribution_daily";
pub const CHARACTERS_CREATED: &str = "characters_created_daily";
pub const PLAYER_DEATHS: &str = "player_deaths_daily";
pub const POPULATION_ROW_LIMIT: usize = 2000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PopulationId {
    LevelDistributionDaily,
    CharactersCreatedDaily,
    PlayerDeathsDaily,
}

closed!(PopulationFilters {});
closed!(PopulationParams {
    query_id: PopulationId,
    params: PopulationFilters,
    from: String,
    to: String,
    grain: HouseGrain
});
closed!(PopulationRow {
    bucket_start: String,
    key: String,
    /// Null when fewer than five accounts are behind the number.
    value: Option<Decimal>
});
closed!(PopulationResult {
    query_id: PopulationId,
    filters: PopulationParams,
    metric_revision: String,
    watermark: Watermark,
    completeness: Completeness,
    context: EconomyContext,
    #[schemars(length(max = 2000))]
    rows: Vec<PopulationRow>
});

#[cfg(test)]
mod tests {
    use crate::{Operation, WireError, schemas};
    use serde_json::{Value, json};

    #[test]
    fn population_queries_are_closed_and_pinned() -> Result<(), WireError> {
        let mut params: Value = serde_json::from_str(include_str!(
            "../../../../docs/contracts/admin-control/v1/fixtures/adm-g14/player_deaths_daily.params.json"
        ))?;
        let mut result: Value = serde_json::from_str(include_str!(
            "../../../../docs/contracts/admin-control/v1/fixtures/adm-g14/player_deaths_daily.result.json"
        ))?;
        let op = Operation::AnalyticsQuery;
        for id in [
            super::LEVEL_DISTRIBUTION,
            super::CHARACTERS_CREATED,
            super::PLAYER_DEATHS,
        ] {
            params["query_id"] = json!(id);
            result["query_id"] = json!(id);
            result["filters"] = params.clone();
            op.validate_versioned_params(1, &params)?;
            op.validate_result(&result)?;
        }
        params["params"]["account_id"] = json!("private");
        result["rows"][0]["accounts"] = json!("4");
        assert!(op.validate_versioned_params(1, &params).is_err());
        assert!(op.validate_result(&result).is_err());
        assert!(schemas()?.contains_key("analytics.query.population.result.schema.json"));
        Ok(())
    }
}
