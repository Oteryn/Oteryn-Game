use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DbQueryReadParams {
    #[schemars(length(min = 1, max = 1024))]
    pub sql: String,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DbQueryReadResult {
    #[schemars(length(max = 5000))]
    pub records: Vec<DbQueryCharacter>,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DbQueryCharacter {
    pub character_id: String,
    pub name: String,
    pub level: DbQueryLevel,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(untagged)]
pub enum DbQueryLevel {
    Known(i64),
    Unavailable,
}

#[cfg(test)]
mod tests {
    use crate::*;
    use serde_json::{Value, json};

    const REQUEST: &str = include_str!(
        "../../../../docs/contracts/admin-control/v1/fixtures/adm-g15/db.query.read.request.json"
    );
    const RESULT: &str = include_str!(
        "../../../../docs/contracts/admin-control/v1/fixtures/adm-g15/db.query.read.succeeded.json"
    );

    #[test]
    fn db_query_read_v1_signed_fixtures_have_closed_params_and_results() -> Result<(), WireError> {
        let op = Operation::DbQueryRead;
        let key = ed25519_dalek::SigningKey::from_bytes(&[7; 32]).verifying_key();
        let request: Request = serde_json::from_str(REQUEST)?;
        let response: Response = serde_json::from_str(RESULT)?;
        verify_signature(&request, &request.signature, &key)?;
        verify_signature(&response, &response.signature, &key)?;
        op.validate_target(&request.target)?;
        op.validate_versioned_params(request.operation_version, &request.params)?;
        assert_eq!(request.operation, op.name());
        assert_eq!(request.actor.permission, op.permission());
        assert_eq!(request.risk_class, RiskClass::R1);
        assert_eq!(request.request_id, response.request_id);

        let mut result: Value = serde_json::from_str(RESULT)?;
        op.validate_result(&result["result"])?;
        assert!(
            op.validate_params(&json!({"sql":"SELECT 1","preview_digest":"old"}))
                .is_err()
        );
        result["result"]["records"][0]["account_id"] = json!("extra");
        assert!(op.validate_result(&result["result"]).is_err());
        assert!(
            op.validate_result(&json!({"records":[{"character_id":"id","name":"name"}]}))
                .is_err()
        );
        Ok(())
    }
}
