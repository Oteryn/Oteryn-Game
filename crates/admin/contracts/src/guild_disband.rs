use crate::{EffectJobPlan, EffectJobStage, EnforcementId, SessionGeneration, WireError, digest};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GuildDisbandParams {
    pub guild_id: EnforcementId,
    pub expected_revision: SessionGeneration,
    #[schemars(regex(pattern = r"^[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}Z$"))]
    pub plan_expires_at: String,
    #[schemars(length(min = 2, max = 27))]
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
pub struct GuildDisbandResult {
    pub guild_id: EnforcementId,
    pub job_id: EnforcementId,
    pub pending_revision: SessionGeneration,
    pub stages: u8,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GuildGetParams {
    pub guild_id: EnforcementId,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GuildDisbandImpact {
    pub guild_id: EnforcementId,
    pub previous_revision: SessionGeneration,
    pub pending_revision: SessionGeneration,
    pub members: u32,
    pub invitations: u32,
    pub guild_gold: u64,
}

impl GuildDisbandParams {
    pub fn plan(
        &self,
        world: &str,
        impact: &GuildDisbandImpact,
    ) -> Result<EffectJobPlan, WireError> {
        if impact.members == 0
            || impact.members > 2_000
            || impact.invitations > 500
            || impact.guild_id.as_str() != self.guild_id.as_str()
            || impact.previous_revision.as_str() != self.expected_revision.as_str()
        {
            return Err("invalid locked Guild disband impact".into());
        }
        let mut phases = vec!["guild.disband.payout"];
        phases.extend(std::iter::repeat_n(
            "guild.disband.members",
            (impact.members as usize - 1).div_ceil(100),
        ));
        phases.extend(std::iter::repeat_n(
            "guild.disband.invitations",
            (impact.invitations as usize).div_ceil(100),
        ));
        phases.push("guild.disband.finalize");
        if self.stage_ids.len() != phases.len()
            || self
                .stage_ids
                .iter()
                .map(EnforcementId::as_str)
                .collect::<std::collections::BTreeSet<_>>()
                .len()
                != phases.len()
        {
            return Err("invalid Guild disband stage identifiers".into());
        }
        let start: u64 = impact.pending_revision.as_str().parse()?;
        start
            .checked_add(phases.len() as u64 - 1)
            .ok_or("Guild revision exhausted")?;
        let stages = phases
            .into_iter()
            .zip(&self.stage_ids)
            .enumerate()
            .map(|(index, (phase, id))| {
                let revision = start + index.saturating_sub(1) as u64;
                let guild_id = self.guild_id.as_str();
                Ok(EffectJobStage {
                    stage_id: id.as_str().into(),
                    operation: phase.into(),
                    deadline: self.plan_expires_at.clone(),
                    targets: vec![json!({"world_id": world, "guild_id": guild_id})],
                    expected_revision_digest: digest(&[
                        world,
                        guild_id,
                        &revision.to_string(),
                        phase,
                    ])?,
                    params: json!({"expected_revision": revision.to_string()}),
                })
            })
            .collect::<Result<_, WireError>>()?;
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
