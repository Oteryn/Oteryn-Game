use super::{Completeness, Decimal, EconomyContext, Watermark};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub const HOUSE_OCCUPANCY: &str = "house_occupancy";

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum HouseOccupancyId {
    HouseOccupancy,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum HouseGrain {
    Day,
}

closed!(HouseOccupancyFilters {});
closed!(HouseOccupancyParams {
    query_id: HouseOccupancyId,
    params: HouseOccupancyFilters,
    from: String,
    to: String,
    grain: HouseGrain
});
closed!(HouseOccupancyRow {
    bucket_start: String,
    occupied: Decimal,
    total: Decimal
});
closed!(HouseOccupancyResult {
    query_id: HouseOccupancyId,
    filters: HouseOccupancyParams,
    metric_revision: String,
    watermark: Watermark,
    completeness: Completeness,
    context: EconomyContext,
    rows: [HouseOccupancyRow; 1]
});

#[cfg(test)]
mod tests {
    use crate::{Operation, WireError, schemas};
    use serde_json::{Value, json};

    #[test]
    fn house_occupancy_contract_is_closed_and_pinned() -> Result<(), WireError> {
        let mut params: Value = serde_json::from_str(include_str!(
            "../../../../docs/contracts/admin-control/v1/fixtures/adm-g14/house_occupancy.params.json"
        ))?;
        let mut result: Value = serde_json::from_str(include_str!(
            "../../../../docs/contracts/admin-control/v1/fixtures/adm-g14/house_occupancy.result.json"
        ))?;
        let op = Operation::AnalyticsQuery;
        op.validate_versioned_params(1, &params)?;
        assert_eq!(result["filters"], params);
        op.validate_result(&result)?;
        params["params"]["house_key"] = json!("private");
        result["rows"][0]["owner"] = json!("private");
        assert!(op.validate_versioned_params(1, &params).is_err());
        assert!(op.validate_result(&result).is_err());

        // The shared ADM-G14 golden check also covers both exported unions.
        assert!(schemas()?.contains_key("analytics.query.house_occupancy.result.schema.json"));
        Ok(())
    }
}
