use super::*;

closed!(IncidentTimelineParams {
    case_id: String,
    world_id: String,
    subject_type: IncidentSubject,
    subject_id: String,
    event_families: Vec<IncidentEventFamily>,
    from: String,
    through: String,
    #[schemars(range(min = 1, max = 100))]
    page_size: u16,
    cursor: Option<String>,
    retention_scope_ref: String,
    #[serde(default)]
    include_restricted: bool,
});

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum IncidentSubject {
    Account,
    Character,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum IncidentEventFamily {
    CaseLinkedGameReceipt,
    SanctionTransition,
    SessionTransition,
}

closed!(IncidentRestrictedRefs {
    source_event_ref: String,
    evidence_ref: String,
});

closed!(IncidentEvidenceEvent {
    event_id: String,
    event_type: IncidentEventFamily,
    occurred_at: String,
    redaction: IncidentRedaction,
    evidence_epoch: String,
    source_revision: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    restricted: Option<IncidentRestrictedRefs>,
});

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum IncidentRedaction {
    Masked,
    Revealed,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum IncidentCutState {
    Complete,
}

closed!(IncidentWatermark {
    evidence_epoch: String,
    source_revision: String,
    covered_through: String,
});

closed!(IncidentTimelinePage {
    events: Vec<IncidentEvidenceEvent>,
    watermark: IncidentWatermark,
    cut_state: IncidentCutState,
    next_cursor: Option<String>,
});

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum IncidentActivityFamily {
    SanctionTransition,
    SessionTransition,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum IncidentSanctionKind {
    BanCharacter,
    Jail,
    Mute,
    Namelock,
    Notation,
    StaffDisconnect,
    StaffMute,
    StaffWarning,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "UPPERCASE", deny_unknown_fields)]
pub enum IncidentActivityTransition {
    Started { session_generation: String },
    Ended {},
    Applied { sanction_kind: IncidentSanctionKind },
    Revoked { sanction_kind: IncidentSanctionKind },
    Expired { sanction_kind: IncidentSanctionKind },
}

closed!(IncidentActivityEvent {
    event_id: String,
    event_type: IncidentActivityFamily,
    transition: IncidentActivityTransition,
    occurred_at: String,
    redaction: IncidentRedaction,
    evidence_epoch: String,
    source_revision: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    restricted: Option<IncidentRestrictedRefs>,
});

closed!(IncidentActivityPage {
    events: Vec<IncidentActivityEvent>,
    watermark: IncidentWatermark,
    cut_state: IncidentCutState,
    // Also tells an empty page from an empty receipt timeline.
    covered_from: String,
    next_cursor: Option<String>,
});
