use oteryn_admin_contracts::{Operation, OperationResult, WireError, activity_schemas, schemas};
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

    let result = json!({
        "context": {"world_id": "00000000-0000-7000-8000-000000000001"},
        "query_id": "dau", "filters": activity, "metric_revision":"activity-utc-day-distinct-epoch-accounts-v1",
        "watermark": null, "completeness": "PARTIAL", "rows": []
    });
    op.validate_versioned_result(2, &result)?;
    assert!(op.validate_versioned_result(1, &result).is_err());
    assert!(matches!(
        serde_json::from_value::<OperationResult>(result)?,
        OperationResult::ActivityQuery(_)
    ));

    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../docs/contracts/admin-control");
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
