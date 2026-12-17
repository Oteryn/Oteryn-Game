use crate::{ErrorCode, Operation, Request, Response, ResultSchemaRevision, WireError};
use schemars::{JsonSchema, Schema, schema_for};
use serde_json::json;
use std::collections::BTreeMap;

type Schemas = BTreeMap<String, String>;

fn insert<T: JsonSchema>(out: &mut Schemas, name: String) -> Result<(), WireError> {
    out.insert(name, serde_json::to_string_pretty(&schema_for!(T))? + "\n");
    Ok(())
}

fn response_schema() -> Result<Schema, WireError> {
    let mut schema = schema_for!(Response);
    let results = schema.ensure_object()["$defs"]["OperationResult"]["anyOf"]
        .as_array_mut()
        .ok_or("missing operation result alternatives")?;
    results.sort_unstable_by(|left, right| left["$ref"].as_str().cmp(&right["$ref"].as_str()));
    Ok(schema)
}

pub(crate) fn insert_pair<P: JsonSchema, R: JsonSchema>(
    out: &mut Schemas,
    name: &str,
) -> Result<(), WireError> {
    insert::<P>(out, format!("{name}.params.schema.json"))?;
    insert::<R>(out, format!("{name}.result.schema.json"))
}

/// Stable schema names and formatting form the shared repository golden contract.
pub fn schemas() -> Result<BTreeMap<String, String>, WireError> {
    let mut out = BTreeMap::new();
    insert::<Request>(&mut out, "request.schema.json".into())?;
    out.insert(
        "result.schema.json".into(),
        serde_json::to_string_pretty(&response_schema()?)? + "\n",
    );
    insert::<crate::NodeCommand>(&mut out, "node-admin.command.schema.json".into())?;
    insert::<crate::NodeAdminRequest>(&mut out, "node-admin.request.schema.json".into())?;
    insert::<crate::NodeAdminReply>(&mut out, "node-admin.reply.schema.json".into())?;
    insert_pair::<crate::KickV2Params, crate::KickResult>(&mut out, "player.kick.v2")?;
    insert_pair::<crate::ItemCorrectionLookup, crate::ItemCorrectionCandidate>(
        &mut out,
        "player.inventory.get.v2",
    )?;
    Operation::insert_schemas(&mut out)?;
    insert_pair::<crate::LedgerQuery, crate::LedgerPage>(&mut out, "admin.ledger.query.v2")?;
    for name in [
        "result.schema.json",
        "admin.ledger.query.result.schema.json",
    ] {
        let mut schema: schemars::Schema =
            serde_json::from_str(out.get(name).ok_or("missing schema")?)?;
        let codes = schema
            .ensure_object()
            .get_mut("$defs")
            .ok_or("missing definitions")?["ErrorCode"]["enum"]
            .as_array_mut()
            .ok_or("missing error codes")?;
        codes.retain(|value| {
            serde_json::from_value::<ErrorCode>(value.clone())
                .is_ok_and(|code| code == code.legacy_result_code())
        });
        out.insert(name.into(), serde_json::to_string_pretty(&schema)? + "\n");
    }
    Ok(out)
}

/// The revision 2 envelope is outside the v1 catalog and its digest.
pub fn result_schema_v2() -> Result<String, WireError> {
    let mut schema = serde_json::to_value(response_schema()?)?;
    crate::staff::extend_result_schema(&mut schema)?;
    let revision = ResultSchemaRevision::V2.number();
    schema["properties"][ResultSchemaRevision::FIELD] = json!({"type":"integer","const":revision});
    schema["required"]
        .as_array_mut()
        .ok_or("missing required envelope properties")?
        .push(json!(ResultSchemaRevision::FIELD));
    Ok(serde_json::to_string_pretty(&schema)? + "\n")
}
