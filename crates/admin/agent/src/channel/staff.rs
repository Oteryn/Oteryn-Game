use crate::policy::timestamp;
use oteryn_admin_contracts::{
    Operation, Request, ResultSchemaRevision, is_platform_account_operation,
    is_platform_account_pending,
};
use serde_json::Value;

pub(super) fn needs_revision_two(operation: &str) -> bool {
    Operation::parse(operation).is_some_and(Operation::is_staff_write)
}

pub(super) fn receipt_time(
    request: &Request,
    revision: ResultSchemaRevision,
    body: &Value,
) -> Option<i64> {
    if revision == ResultSchemaRevision::V2
        && is_platform_account_operation(request)
        && request.target.account_ref.is_some()
        && request.target.character_id.is_none()
        && !request.dry_run
        && is_platform_account_pending(body)
        && body["status"] == "in_progress"
        && body["game_ledger_id"].is_string()
        && body["completed_at"].is_null()
    {
        // The signed Game ledger UUIDv7 records when this receipt was created.
        let ledger = uuid::Uuid::parse_str(body["game_ledger_id"].as_str()?).ok()?;
        if ledger.get_version_num() != 7 {
            return None;
        }
        return i64::try_from(ledger.get_timestamp()?.to_unix().0).ok();
    }
    body["completed_at"].as_str().and_then(timestamp)
}
