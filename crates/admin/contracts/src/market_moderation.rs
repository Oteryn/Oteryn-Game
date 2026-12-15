use crate::{EnforcementId, Target};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use schemars::JsonSchema;
use serde::{Deserialize, Deserializer, Serialize};
use std::num::{NonZeroU32, NonZeroU64};

const MAX_OFFER_GOLD: u64 = 999_999_999_999;
const MAX_OFFER_UNITS: u32 = 64_000;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MarketCancelParams {
    pub offer_id: EnforcementId,
    #[serde(default, deserialize_with = "decode_preview_digest")]
    #[schemars(regex(pattern = "^[A-Za-z0-9_-]{42}[AEIMQUYcgkosw048]$"))]
    pub preview_digest: Option<String>,
}

pub(crate) fn decode_preview_digest<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<String>, D::Error> {
    let value = Option::<String>::deserialize(deserializer)?;
    if value.as_deref().is_some_and(|s| {
        s.len() != 43
            || URL_SAFE_NO_PAD
                .decode(s)
                .map_or(true, |bytes| bytes.len() != 32)
    }) {
        return Err(serde::de::Error::custom(
            "expected a base64url SHA-256 digest",
        ));
    }
    Ok(value)
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "outcome", rename_all = "snake_case", deny_unknown_fields)]
pub enum MarketCancelResult {
    GoldReturned {
        settlement_id: EnforcementId,
        #[serde(deserialize_with = "decode_gold")]
        #[schemars(range(max = MAX_OFFER_GOLD))]
        gold: NonZeroU64,
    },
    GoldHeld {
        settlement_id: EnforcementId,
        #[serde(deserialize_with = "decode_gold")]
        #[schemars(range(max = MAX_OFFER_GOLD))]
        gold: NonZeroU64,
    },
    ItemsReturned {
        settlement_id: EnforcementId,
        #[serde(deserialize_with = "decode_units")]
        #[schemars(range(max = MAX_OFFER_UNITS))]
        item_units: NonZeroU32,
    },
}

fn decode_gold<'de, D: Deserializer<'de>>(deserializer: D) -> Result<NonZeroU64, D::Error> {
    let gold = NonZeroU64::deserialize(deserializer)?;
    if gold.get() > MAX_OFFER_GOLD {
        return Err(serde::de::Error::custom(
            "Market offer gold exceeds its limit",
        ));
    }
    Ok(gold)
}

fn decode_units<'de, D: Deserializer<'de>>(deserializer: D) -> Result<NonZeroU32, D::Error> {
    let units = NonZeroU32::deserialize(deserializer)?;
    if units.get() > MAX_OFFER_UNITS {
        return Err(serde::de::Error::custom(
            "Market offer units exceed their limit",
        ));
    }
    Ok(units)
}

pub(crate) fn valid_target(target: &Target) -> bool {
    target
        .world_id
        .as_ref()
        .is_some_and(|id| EnforcementId::try_from(id.clone()).is_ok())
        && target.node_id.is_none()
        && target.character_id.is_none()
        && target.account_ref.is_none()
}

/// The locked inputs from the native Market settlement owner.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MarketCancelImpact {
    pub world_id: EnforcementId,
    pub offer_id: EnforcementId,
    pub side: u16,
    pub remaining: NonZeroU32,
    pub expires_at_us: i64,
    pub gold_returned: u64,
    pub gold_held: u64,
    pub items: Vec<MarketEscrowItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MarketEscrowItem {
    pub item_id: EnforcementId,
    pub units: NonZeroU32,
}

/// A Market dry run has a durable receipt and no settlement identifier.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MarketCancelPreviewReceipt {
    pub ledger_id: String,
    pub request_id: String,
    pub operation_id: String,
    pub completed_at: String,
    pub preview: crate::Preview,
}
