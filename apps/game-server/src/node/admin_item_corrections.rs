//! Item correction registrations for the ADM effect owner.

use super::{
    Attempt, E, NodeResult, Preview, PreviewImpact, Reply, Request, bind_effect_preview, refused,
};
use crate::admin_item_compensation::{
    CompensationFailure, dispatch_compensation, preview_node_compensation,
};
use crate::admin_item_confiscation::{
    PreviewFailure, dispatch_confiscation, preview_node_confiscation,
};
use oteryn_admin_contracts::{
    CompensationRefusal, CompensationResult, ConfiscationRefusal, ConfiscationResult,
};
use sqlx::PgTransaction;

pub(super) async fn compensate(
    tx: &mut PgTransaction<'_>,
    request: &Request,
    agent: &str,
    attempt: Attempt,
) -> Result<(NodeResult, Option<Preview>), Reply> {
    if attempt != Attempt::Registered {
        return Err(refused(E::AdmForbidden));
    }
    if request.dry_run {
        let projection = preview_node_compensation(tx, request)
            .await
            .map_err(compensation_error)?;
        let digest = bind_effect_preview(
            tx,
            request,
            PreviewImpact::CharacterItemCompensate {
                projection: Box::new(projection.clone()),
            },
        )
        .await?;
        let mut preview = projection.preview.clone();
        preview.digest = digest;
        return Ok((
            NodeResult::CharacterItemCompensate(CompensationResult::Preview(projection)),
            Some(preview),
        ));
    }
    let effect = dispatch_compensation(tx, request, agent)
        .await
        .map_err(compensation_error)?;
    Ok((
        NodeResult::CharacterItemCompensate(CompensationResult::Committed(effect)),
        None,
    ))
}

pub(super) async fn confiscate(
    tx: &mut PgTransaction<'_>,
    request: &Request,
    agent: &str,
    attempt: Attempt,
) -> Result<(NodeResult, Option<Preview>), Reply> {
    if attempt != Attempt::Registered {
        return Err(refused(E::AdmForbidden));
    }
    if request.dry_run {
        let projection = preview_node_confiscation(tx, request)
            .await
            .map_err(confiscation_error)?;
        let digest = bind_effect_preview(
            tx,
            request,
            PreviewImpact::CharacterItemConfiscate {
                projection: Box::new(projection.clone()),
            },
        )
        .await?;
        let mut preview = projection.preview.clone();
        preview.digest = digest;
        return Ok((
            NodeResult::CharacterItemConfiscate(ConfiscationResult::Preview(projection)),
            Some(preview),
        ));
    }
    let effect = dispatch_confiscation(tx, request, agent)
        .await
        .map_err(confiscation_error)?;
    Ok((
        NodeResult::CharacterItemConfiscate(ConfiscationResult::Committed(effect)),
        None,
    ))
}

fn compensation_error(error: CompensationFailure) -> Reply {
    match error {
        CompensationFailure::ReadFailed => Reply::ReadFailed,
        CompensationFailure::NotIssued(code) => refused(code),
        CompensationFailure::LossRefusal(code) => refused(match code {
            CompensationRefusal::CorrectionAlreadyApplied => E::CorrectionAlreadyApplied,
            CompensationRefusal::InvalidItemDefinition => E::InvalidItemDefinition,
            CompensationRefusal::InventoryCapacity => E::InventoryCapacity,
            CompensationRefusal::LossAllowanceExceeded => E::LossAllowanceExceeded,
            CompensationRefusal::ProvenanceUnverified => E::ProvenanceUnverified,
            CompensationRefusal::QuantityLimit => E::QuantityLimit,
        }),
    }
}

fn confiscation_error(error: PreviewFailure) -> Reply {
    match error {
        PreviewFailure::ReadFailed => Reply::ReadFailed,
        PreviewFailure::NotIssued(code) => refused(code),
        PreviewFailure::CustodyRefusal(code) => refused(match code {
            ConfiscationRefusal::CorrectionAlreadyApplied => E::CorrectionAlreadyApplied,
            ConfiscationRefusal::InvalidItemDefinition => E::InvalidItemDefinition,
            ConfiscationRefusal::ItemCustodyMismatch => E::ItemCustodyMismatch,
            ConfiscationRefusal::ItemHeldInEscrow => E::ItemHeldInEscrow,
            ConfiscationRefusal::ProvenanceUnverified => E::ProvenanceUnverified,
        }),
    }
}
