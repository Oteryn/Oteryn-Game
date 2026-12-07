use crate::{Operation, Request, Response, ResultSchemaRevision, WireError};
use schemars::{JsonSchema, schema_for};
use serde_json::json;
use std::collections::BTreeMap;

type Schemas = BTreeMap<String, String>;

fn insert<T: JsonSchema>(out: &mut Schemas, name: String) -> Result<(), WireError> {
    out.insert(name, serde_json::to_string_pretty(&schema_for!(T))? + "\n");
    Ok(())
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
    insert::<Response>(&mut out, "result.schema.json".into())?;
    insert::<crate::NodeCommand>(&mut out, "node-admin.command.schema.json".into())?;
    insert::<crate::NodeAdminRequest>(&mut out, "node-admin.request.schema.json".into())?;
    insert::<crate::NodeAdminReply>(&mut out, "node-admin.reply.schema.json".into())?;
    insert_pair::<crate::KickV2Params, crate::KickResult>(&mut out, "player.kick.v2")?;
    Operation::insert_schemas(&mut out)?;
    Ok(out)
}

/// The revision 2 envelope is outside the v1 catalog and its digest.
pub fn result_schema_v2() -> Result<String, WireError> {
    let mut schema = serde_json::to_value(schema_for!(Response))?;
    let mut staff = serde_json::to_value(schema_for!(crate::StaffResult))?;
    let staff_definitions = staff
        .as_object_mut()
        .ok_or("invalid staff schema")?
        .remove("$defs")
        .and_then(|definitions| definitions.as_object().cloned())
        .ok_or("missing staff definitions")?;
    let definitions = schema["$defs"]
        .as_object_mut()
        .ok_or("missing result definitions")?;
    definitions.extend(staff_definitions);
    staff
        .as_object_mut()
        .ok_or("invalid staff schema")?
        .remove("$schema");
    definitions.insert("StaffResult".into(), staff);
    definitions
        .get_mut("OperationResult")
        .ok_or("missing result union")?["anyOf"]
        .as_array_mut()
        .ok_or("invalid result union")?
        .push(json!({"$ref":"#/$defs/StaffResult"}));
    let revision = ResultSchemaRevision::V2.number();
    schema["properties"][ResultSchemaRevision::FIELD] = json!({"type":"integer","const":revision});
    schema["required"]
        .as_array_mut()
        .ok_or("missing required envelope properties")?
        .push(json!(ResultSchemaRevision::FIELD));
    Ok(serde_json::to_string_pretty(&schema)? + "\n")
}
