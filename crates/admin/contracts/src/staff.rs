//! Staff operation version 1, carried only by the negotiated result revision 2.
use crate::{Operation, RiskClass, WireError};
use schemars::JsonSchema;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, json};

#[derive(Debug, Default)]
pub enum StaffExpiry {
    #[default]
    Absent,
    Temporary(String),
    Permanent,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StaffParams {
    #[schemars(length(min = 1))]
    pub sanction_id: String,
    #[schemars(range(min = 1, max = 9_007_199_254_740_991_i64))]
    pub sanction_revision: i64,
    #[schemars(length(max = 32))]
    pub evidence_refs: Vec<String>,
    #[serde(default, deserialize_with = "expiry")]
    #[schemars(with = "Option<String>")]
    pub expires_at: StaffExpiry,
    #[serde(default, deserialize_with = "present_string")]
    pub preview_digest: Option<String>,
}

fn expiry<'de, D: Deserializer<'de>>(d: D) -> Result<StaffExpiry, D::Error> {
    Ok(Option::<String>::deserialize(d)?.map_or(StaffExpiry::Permanent, StaffExpiry::Temporary))
}

fn present_string<'de, D: Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    String::deserialize(d).map(Some)
}

impl StaffParams {
    pub fn minimum(&self, op: Operation) -> RiskClass {
        if op == Operation::StaffBan && matches!(self.expires_at, StaffExpiry::Permanent) {
            RiskClass::R4
        } else {
            RiskClass::R3
        }
    }

    pub(crate) fn validate(&self, op: Operation) -> Result<(), WireError> {
        if self.sanction_id.is_empty()
            || !(1..=9_007_199_254_740_991).contains(&self.sanction_revision)
            || self.evidence_refs.len() > 32
            || self.evidence_refs.iter().any(String::is_empty)
            || self.preview_digest.as_ref().is_some_and(String::is_empty)
            || matches!(op, Operation::StaffBan | Operation::StaffNamelock)
                == matches!(self.expires_at, StaffExpiry::Absent)
        {
            return Err("invalid staff operation parameters".into());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum StaffResultKind {
    WarningRecorded,
    NotationRecorded,
    Namelocked,
    TemporaryBan,
    PermanentBan,
    Unbanned,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum StaffEnforcement {
    Applied,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StaffResult {
    pub staff_result: StaffResultKind,
    pub enforcement: StaffEnforcement,
    #[schemars(length(min = 1))]
    pub sanction_id: String,
    #[schemars(range(min = 1, max = 9_007_199_254_740_991_i64))]
    pub sanction_revision: i64,
    #[schemars(length(max = 32))]
    pub evidence_refs: Vec<String>,
}

impl StaffResult {
    pub(crate) fn validate_for(&self, op: Operation) -> Result<(), WireError> {
        use StaffResultKind::*;
        let matches = matches!(
            (op, self.staff_result),
            (Operation::StaffBan, TemporaryBan | PermanentBan)
                | (Operation::StaffNamelock, Namelocked)
                | (Operation::StaffNotation, NotationRecorded)
                | (Operation::StaffUnban, Unbanned)
                | (Operation::StaffWarning, WarningRecorded)
        );
        if !matches
            || self.sanction_id.is_empty()
            || !(1..=9_007_199_254_740_991).contains(&self.sanction_revision)
            || self.evidence_refs.len() > 32
            || self.evidence_refs.iter().any(String::is_empty)
        {
            return Err("invalid staff operation result".into());
        }
        Ok(())
    }
}

pub(crate) fn extend_result_schema(schema: &mut Value) -> Result<(), WireError> {
    let mut staff = serde_json::to_value(schemars::schema_for!(StaffResult))?;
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
    schema["allOf"] = json!([
        {
            "if": {
                "required": ["progress"],
                "properties": {"progress": {
                    "type": "object", "required": ["text"],
                    "properties": {"text": {"const": crate::PLATFORM_ACCOUNT_ENFORCEMENT}}
                }}
            },
            "then": {
                "required": ["status", "result", "error", "dry_run_preview", "completed_at", "game_ledger_id"],
                "properties": {
                    "status": {"const": "in_progress"}, "result": {"type": "null"},
                    "error": {"type": "null"}, "dry_run_preview": {"type": "null"},
                    "completed_at": {"type": "null"}, "game_ledger_id": {"type": "string"},
                    "progress": {"properties": {"step": {"const": 1}, "of": {"const": 2}}}
                }
            }
        },
        {
            "if": {
                "required": ["result"],
                "properties": {"result": {"type": "object", "required": ["staff_result"]}}
            },
            "then": {
                "required": ["status", "error", "dry_run_preview", "completed_at"],
                "properties": {
                    "status": {"const": "succeeded"}, "error": {"type": "null"},
                    "dry_run_preview": {"type": "null"}, "completed_at": {"type": "string"}
                }
            }
        }
    ]);
    Ok(())
}
