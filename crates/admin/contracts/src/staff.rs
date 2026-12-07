//! Staff operation version 1, carried only by the negotiated result revision 2.
use crate::{Operation, RiskClass, WireError};
use schemars::JsonSchema;
use serde::{Deserialize, Deserializer, Serialize};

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
