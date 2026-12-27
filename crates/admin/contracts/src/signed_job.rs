//! The signed binding between an ADM command and its deferred job plan.
use crate::{EffectJobPlan, EffectJobStage, EnforcementId, ErrorCode, Request, moderation_plan};
use std::collections::BTreeSet;

/// Largest number of stages one shared deferred job can hold.
pub const MAX_JOB_STAGES: usize = 32;

/// The three signed plan members of a command. A command carries all of them
/// or none; an execution always carries them.
pub(crate) struct SignedJob<'a> {
    pub expires_at: &'a str,
    pub stage_ids: &'a [EnforcementId],
    plan_digest: &'a str,
}

impl<'a> SignedJob<'a> {
    pub(crate) fn read(
        request: &Request,
        expires_at: Option<&'a String>,
        stage_ids: Option<&'a Vec<EnforcementId>>,
        plan_digest: Option<&'a String>,
    ) -> Result<Option<Self>, ErrorCode> {
        match (expires_at, stage_ids, plan_digest) {
            (Some(expires_at), Some(stage_ids), Some(plan_digest)) => Ok(Some(Self {
                expires_at,
                stage_ids,
                plan_digest,
            })),
            // A dry run without the members returns the scope a job is planned from.
            (None, None, None) if request.dry_run => Ok(None),
            _ => Err(ErrorCode::AdmInvalidParams),
        }
    }

    /// Compare the plan Game built with the one the request signs.
    pub(crate) fn check(&self, request: &Request, plan: &EffectJobPlan) -> Result<(), ErrorCode> {
        // The execution uses the derived job ID; its dry run must not consume it.
        if request.dry_run == (request.admin_operation_id == plan.job_id) {
            return Err(ErrorCode::AdmInvalidParams);
        }
        if plan.digest().map_err(|_| ErrorCode::AdmInternal)? != self.plan_digest {
            return Err(ErrorCode::AdmPreviewStale);
        }
        Ok(())
    }
}

/// Refuse stage IDs that cannot name `count` separate stages. A different
/// count means that the planned scope changed after it was signed.
pub(crate) fn check_stage_ids(stage_ids: &[EnforcementId], count: usize) -> Result<(), ErrorCode> {
    if count > MAX_JOB_STAGES {
        return Err(ErrorCode::AdmLimitExceeded);
    }
    let distinct: BTreeSet<_> = stage_ids.iter().map(EnforcementId::as_str).collect();
    if stage_ids.is_empty() || distinct.len() != stage_ids.len() {
        return Err(ErrorCode::AdmInvalidParams);
    }
    if stage_ids.len() != count {
        return Err(ErrorCode::AdmPreviewStale);
    }
    Ok(())
}

pub(crate) fn assemble(
    expires_at: &str,
    stage_ids: &[EnforcementId],
    stages: Vec<EffectJobStage>,
) -> Result<EffectJobPlan, ErrorCode> {
    Ok(EffectJobPlan {
        contract: "oteryn.admin-effect-job.v1".into(),
        job_id: moderation_plan::job_id(stage_ids)
            .map_err(|_| ErrorCode::AdmInvalidParams)?
            .as_str()
            .into(),
        expires_at: expires_at.into(),
        stages,
    })
}
