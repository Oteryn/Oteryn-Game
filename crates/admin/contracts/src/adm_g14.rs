use super::{Completeness, Decimal, EconomyContext, Watermark};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub const KILLS_BY_CREATURE: &str = "kills_by_creature";
pub const KILL_ROW_LIMIT: usize = 2000;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum KillsByCreatureId {
    KillsByCreature,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum KillGrain {
    Day,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[schemars(!try_from)]
#[serde(try_from = "String")]
pub struct CreatureTypeId(
    #[schemars(length(min = 1, max = 255), regex(pattern = "^[A-Za-z0-9:._/-]+$"))] String,
);

impl CreatureTypeId {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for CreatureTypeId {
    type Error = &'static str;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        if (1..=255).contains(&value.len())
            && value
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b":._/-".contains(&b))
        {
            Ok(Self(value))
        } else {
            Err("expected a creature definition key")
        }
    }
}

closed!(KillsByCreatureFilters {
    creature_type_id: Option<CreatureTypeId>
});
closed!(KillsByCreatureParams {
    query_id: KillsByCreatureId,
    params: KillsByCreatureFilters,
    from: String,
    to: String,
    grain: KillGrain
});
closed!(CreatureKillRow {
    bucket_start: String,
    creature_type_id: CreatureTypeId,
    boss: bool,
    kills: Decimal
});
closed!(KillsByCreatureResult {
    query_id: KillsByCreatureId,
    filters: KillsByCreatureParams,
    metric_revision: String,
    watermark: Watermark,
    completeness: Completeness,
    context: EconomyContext,
    rows: KillRows
});

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[schemars(!try_from)]
#[serde(try_from = "Vec<CreatureKillRow>")]
pub struct KillRows(#[schemars(length(max = 2000))] Vec<CreatureKillRow>);

impl TryFrom<Vec<CreatureKillRow>> for KillRows {
    type Error = &'static str;

    fn try_from(rows: Vec<CreatureKillRow>) -> Result<Self, Self::Error> {
        if rows.len() > KILL_ROW_LIMIT {
            return Err("too many creature kill rows");
        }
        Ok(Self(rows))
    }
}

#[cfg(test)]
mod tests {
    use crate::{Operation, WireError, schemas};
    use serde_json::{Value, json};

    const PARAMS: &str = include_str!(
        "../../../../docs/contracts/admin-control/v1/fixtures/adm-g14/kills_by_creature.params.json"
    );
    const INVALID_PARAMS: &str = include_str!(
        "../../../../docs/contracts/admin-control/v1/fixtures/adm-g14/kills_by_creature.invalid-params.json"
    );
    const RESULT: &str = include_str!(
        "../../../../docs/contracts/admin-control/v1/fixtures/adm-g14/kills_by_creature.result.json"
    );

    #[test]
    fn kills_by_creature_closed_named_contract_matches_pins() -> Result<(), WireError> {
        let op = Operation::AnalyticsQuery;
        let params = serde_json::from_str(PARAMS)?;
        let mut result: Value = serde_json::from_str(RESULT)?;
        assert_eq!(result["filters"], params);
        op.validate_versioned_params(1, &params)?;
        assert!(
            op.validate_versioned_params(1, &serde_json::from_str(INVALID_PARAMS)?)
                .is_err()
        );
        op.validate_result(&result)?;
        result["rows"][0]["character_id"] = json!("unexpected");
        assert!(op.validate_result(&result).is_err());

        if std::env::var_os("UPDATE_ADMIN_GOLDENS").is_none() {
            let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../../docs/contracts/admin-control/v1");
            for (name, schema) in schemas()? {
                let path = root.join(name);
                assert_eq!(
                    std::fs::read_to_string(&path)?,
                    schema,
                    "{}",
                    path.display()
                );
            }
        }
        Ok(())
    }
}
