use crate::{EffectJobPlan, EffectJobStage, EnforcementId, SessionGeneration, WireError, digest};
use schemars::JsonSchema;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::json;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HouseModerationParams {
    #[serde(deserialize_with = "decode_house_key")]
    #[schemars(
        length(max = 512),
        regex(pattern = r"^oteryn:content\.house\.[a-z0-9_]+$")
    )]
    pub house_key: String,
    pub expected_revision: SessionGeneration,
    #[schemars(regex(pattern = r"^[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}Z$"))]
    pub plan_expires_at: String,
    #[schemars(length(min = 2, max = 21))]
    pub stage_ids: Vec<EnforcementId>,
    #[schemars(regex(pattern = "^[A-Za-z0-9_-]{42}[AEIMQUYcgkosw048]$"))]
    pub plan_digest: String,
    #[serde(
        default,
        deserialize_with = "crate::market_moderation::decode_preview_digest"
    )]
    #[schemars(regex(pattern = "^[A-Za-z0-9_-]{42}[AEIMQUYcgkosw048]$"))]
    pub preview_digest: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HouseTransferParams {
    #[serde(deserialize_with = "decode_house_key")]
    #[schemars(
        length(max = 512),
        regex(pattern = r"^oteryn:content\.house\.[a-z0-9_]+$")
    )]
    pub house_key: String,
    pub offer_id: EnforcementId,
    pub expected_revision: SessionGeneration,
    #[schemars(regex(pattern = r"^[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}Z$"))]
    pub plan_expires_at: String,
    #[schemars(length(min = 2, max = 21))]
    pub stage_ids: Vec<EnforcementId>,
    #[schemars(regex(pattern = "^[A-Za-z0-9_-]{42}[AEIMQUYcgkosw048]$"))]
    pub plan_digest: String,
    #[serde(
        default,
        deserialize_with = "crate::market_moderation::decode_preview_digest"
    )]
    #[schemars(regex(pattern = "^[A-Za-z0-9_-]{42}[AEIMQUYcgkosw048]$"))]
    pub preview_digest: Option<String>,
}

impl From<HouseTransferParams> for HouseModerationParams {
    fn from(params: HouseTransferParams) -> Self {
        Self {
            house_key: params.house_key,
            expected_revision: params.expected_revision,
            plan_expires_at: params.plan_expires_at,
            stage_ids: params.stage_ids,
            plan_digest: params.plan_digest,
            preview_digest: params.preview_digest,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HouseModerationResult {
    pub house_key: String,
    pub job_id: EnforcementId,
    pub ownership_generation: SessionGeneration,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HouseGetParams {
    #[serde(deserialize_with = "decode_house_key")]
    #[schemars(
        length(max = 512),
        regex(pattern = r"^oteryn:content\.house\.[a-z0-9_]+$")
    )]
    pub house_key: String,
    pub offer_id: Option<EnforcementId>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HouseModerationImpact {
    pub world_id: EnforcementId,
    pub house_key: String,
    pub owner_character_id: EnforcementId,
    pub revision: SessionGeneration,
    pub ownership_generation: SessionGeneration,
    pub acl_revision: SessionGeneration,
    pub item_count: u32,
    pub bound_to_other: u32,
    pub contents_digest: String,
    pub drain_batches: u8,
    pub sale: Option<HouseSaleImpact>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HouseSaleImpact {
    pub offer_id: EnforcementId,
    pub recipient: EnforcementId,
    pub price: u64,
    pub rent: u64,
    pub due_at_unix_ms: i64,
}

impl HouseModerationParams {
    pub fn plan(&self, impact: &HouseModerationImpact) -> Result<EffectJobPlan, WireError> {
        if impact.house_key != self.house_key
            || impact.revision.as_str() != self.expected_revision.as_str()
            || !(1..=20).contains(&impact.drain_batches)
            || self.stage_ids.len() != usize::from(impact.drain_batches) + 1
            || self
                .stage_ids
                .iter()
                .map(EnforcementId::as_str)
                .collect::<std::collections::BTreeSet<_>>()
                .len()
                != self.stage_ids.len()
        {
            return Err("invalid House moderation stage identities or revision".into());
        }
        let world = impact.world_id.as_str();
        let revision = impact.revision.as_str();
        let house = &impact.house_key;
        let contents = &impact.contents_digest;
        let mut target = json!({"world_id":world,"house_key":house});
        if let Some(sale) = &impact.sale {
            target["character_id"] = json!(sale.recipient.as_str());
        }
        let stages = self.stage_ids.iter().enumerate().map(|(step,id)| {
            let phase = if step == 0 { "house.disposition.freeze" } else { "house.disposition.drain" };
            Ok(EffectJobStage {
                stage_id: id.as_str().into(),
                operation: phase.into(),
                deadline: self.plan_expires_at.clone(),
                targets: vec![target.clone()],
                expected_revision_digest: digest(&[world,house,revision,contents,phase,&step.to_string()])?,
                params: json!({"expected_revision":revision,"contents_digest":contents,"step":step}),
            })
        }).collect::<Result<_,WireError>>()?;
        Ok(EffectJobPlan {
            contract: "oteryn.admin-effect-job.v1".into(),
            job_id: crate::moderation_plan::job_id(&self.stage_ids)?
                .as_str()
                .into(),
            expires_at: self.plan_expires_at.clone(),
            stages,
        })
    }
}

fn decode_house_key<'de, D: Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    let key = String::deserialize(deserializer)?;
    if key.len() > 512
        || !key
            .strip_prefix("oteryn:content.house.")
            .is_some_and(|part| {
                !part.is_empty()
                    && part
                        .bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
            })
    {
        return Err(serde::de::Error::custom("invalid named House key"));
    }
    Ok(key)
}
