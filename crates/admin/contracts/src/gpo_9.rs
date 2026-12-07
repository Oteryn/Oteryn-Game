use crate::{ErrorCode, Preview};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub const CONFISCATE_OPERATION: &str = "character.item.confiscate";
pub const CONFISCATE_PERMISSION: &str = "game.player.item.confiscate";
pub const CONFISCATE_VERSION: u32 = 1;
pub const CONFISCATE_MAX_QUANTITY: u32 = 100;

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ConfiscationSource {
    CharacterBackpack,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ConfiscationParams {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview_digest: Option<String>,
    pub expected_inventory_revision: String,
    pub item_definition_key: String,
    pub definition_revision: String,
    #[schemars(range(min = 1, max = 100))]
    pub quantity: u32,
    pub provenance_ref: String,
    pub line_id: String,
    pub item_instance_id: String,
    pub custody_location: ConfiscationSource,
    pub expected_custody_revision: String,
}

impl ConfiscationParams {
    pub fn decode(value: &serde_json::Value) -> Result<Self, ErrorCode> {
        let params: Self =
            serde_json::from_value(value.clone()).map_err(|_| ErrorCode::AdmInvalidParams)?;
        if !(1..=CONFISCATE_MAX_QUANTITY).contains(&params.quantity) {
            return Err(ErrorCode::AdmLimitExceeded);
        }
        let valid_definition =
            |value: &str| !value.is_empty() && value.len() <= 512 && value.trim() == value;
        let valid_digest = |value: &str| {
            value.len() == 43
                && URL_SAFE_NO_PAD
                    .decode(value)
                    .is_ok_and(|hash| hash.len() == 32)
        };
        let valid_revision = |value: &str| {
            value
                .parse::<u64>()
                .is_ok_and(|number| number > 0 && number.to_string() == value)
        };
        if !valid_definition(&params.item_definition_key)
            || !valid_definition(&params.definition_revision)
            || !valid_digest(&params.expected_inventory_revision)
            || !valid_revision(&params.expected_custody_revision)
        {
            return Err(ErrorCode::AdmInvalidParams);
        }
        Ok(params)
    }
}

#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ConfiscationPreview {
    pub item_instance_id: String,
    pub item_definition_key: String,
    pub definition_revision: String,
    pub quantity: u32,
    pub provenance_ref: String,
    pub line_id: String,
    pub custody_location: ConfiscationSource,
    pub parent_item_instance_id: String,
    pub placement_ordinal: String,
    pub inventory_revision: String,
    pub custody_revision: String,
    pub preview: Preview,
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ConfiscationRefusal {
    CorrectionAlreadyApplied,
    InvalidItemDefinition,
    ProvenanceUnverified,
    ItemCustodyMismatch,
    ItemHeldInEscrow,
}

pub const COMPENSATE_OPERATION: &str = "character.item.compensate";
pub const COMPENSATE_PERMISSION: &str = "game.player.item.compensate";
pub const COMPENSATE_VERSION: u32 = 1;
pub const COMPENSATE_R3_MAX_QUANTITY: u32 = 20;
pub const COMPENSATE_MAX_QUANTITY: u32 = 100;

#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CompensationParams {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview_digest: Option<String>,
    pub expected_inventory_revision: String,
    pub item_definition_key: String,
    pub definition_revision: String,
    #[schemars(range(min = 1, max = 100))]
    pub quantity: u32,
    pub provenance_ref: String,
    pub line_id: String,
    pub loss_id: String,
    pub expected_loss_revision: String,
}

impl CompensationParams {
    pub fn minimum_risk(&self) -> crate::RiskClass {
        if self.quantity > COMPENSATE_R3_MAX_QUANTITY {
            crate::RiskClass::R4
        } else {
            crate::RiskClass::R3
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum CompensationRefusal {
    CorrectionAlreadyApplied,
    InvalidItemDefinition,
    QuantityLimit,
    ProvenanceUnverified,
    LossAllowanceExceeded,
    InventoryCapacity,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CompensationPreview {
    pub loss_id: String,
    pub provenance_ref: String,
    pub definition_key: String,
    pub definition_revision: String,
    pub quantity: u32,
    pub remaining_quantity: i64,
    pub inventory_revision: String,
    pub loss_revision: String,
    pub preview: Preview,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CompensationEffect {
    pub item_instance_id: String,
    pub quantity: u32,
    pub inventory_revision: String,
    pub custody_revision: String,
    pub loss_revision: String,
    pub remaining_quantity: i64,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ConfiscationCandidate {
    pub item_instance_id: String,
    pub custody_location: ConfiscationSource,
    pub item_definition_key: String,
    pub definition_revision: String,
    pub quantity: u32,
    pub provenance_ref: String,
    pub expected_inventory_revision: String,
    pub expected_custody_revision: String,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CompensationCandidate {
    pub loss_id: String,
    pub item_definition_key: String,
    pub definition_revision: String,
    pub remaining_quantity: i64,
    pub provenance_ref: String,
    pub expected_inventory_revision: String,
    pub expected_loss_revision: String,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ConfiscationEffect {
    pub item_instance_id: String,
    pub quantity: u32,
    pub inventory_revision: String,
    pub custody_revision: String,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
#[serde(untagged)]
pub enum ConfiscationResult {
    Committed(ConfiscationEffect),
    Preview(ConfiscationPreview),
}

#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
#[serde(untagged)]
pub enum CompensationResult {
    Committed(CompensationEffect),
    Preview(CompensationPreview),
}

#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ItemCorrectionLookup {
    Compensation { loss_id: String },
    Confiscation { item_instance_id: String },
}

#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
#[serde(
    tag = "kind",
    content = "candidate",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum ItemCorrectionCandidate {
    Compensation(CompensationCandidate),
    Confiscation(ConfiscationCandidate),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ItemCorrectionPreviewImpact {
    CharacterItemCompensate {
        projection: Box<CompensationPreview>,
    },
    CharacterItemConfiscate {
        projection: Box<ConfiscationPreview>,
    },
}

impl crate::EffectPreviewImpact for ItemCorrectionPreviewImpact {
    fn operation(&self) -> &str {
        match self {
            Self::CharacterItemCompensate { .. } => COMPENSATE_OPERATION,
            Self::CharacterItemConfiscate { .. } => CONFISCATE_OPERATION,
        }
    }
}
