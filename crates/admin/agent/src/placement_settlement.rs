//! Placement-specific Game control reconciliation. The original result stays
//! immutable, including after a newer admitted recovery cut.
use ed25519_dalek::{SigningKey, VerifyingKey};
use oteryn_admin_contracts::{
    ErrorCode as E, NodeCommand, Operation, PlacementSettlementEvidence, Request,
    SignedPlacementSettlement, effect_command_digest, effect_intent_digest, verify_signature,
};
use sqlx::{PgPool, types::Json};

/// The Game control caller resolves the original signer from the environment's
/// trusted issuance records and supplies the current agent key and route epoch.
/// No pending or conflicting status is represented as a settlement receipt.
pub async fn reconcile_placement_settlement(
    control: &PgPool,
    original: &Request,
    original_signer: &VerifyingKey,
    recovery_generation: u64,
    owner: (&str, i64),
    issuer: &str,
    signing_key: &SigningKey,
) -> Result<Option<SignedPlacementSettlement>, E> {
    let op = Operation::CharacterTransferPlacement;
    if original.operation != op.name()
        || original.dry_run
        || !op.supports_version(original.operation_version)
    {
        return Err(E::AdmUnknownOperation);
    }
    verify_signature(original, &original.signature, original_signer)
        .map_err(|_| E::AdmBadSignature)?;
    let NodeCommand::CharacterTransferPlacement(params) = NodeCommand::decode(original)? else {
        return Err(E::AdmUnknownOperation);
    };
    if !params.matches_request(original) {
        return Err(E::AdmInvalidParams);
    }
    let digest = effect_intent_digest(original).map_err(|_| E::AdmInvalidParams)?;
    let command_digest = effect_command_digest(original).map_err(|_| E::AdmInvalidParams)?;
    let mut tx = control.begin().await.map_err(|_| E::AdmTargetUnavailable)?;
    let evidence: Option<Json<PlacementSettlementEvidence>> = sqlx::query_scalar(
        "SELECT game_character_placement_settlement($1,$2,$3,$4,$5,$6,$7::text::numeric)",
    )
    .bind(Json(original))
    .bind(issuer)
    .bind(digest)
    .bind(command_digest)
    .bind(owner.0)
    .bind(owner.1)
    .bind(recovery_generation.to_string())
    .fetch_one(&mut *tx)
    .await
    .map_err(|_| E::AdmTargetUnavailable)?;
    tx.commit().await.map_err(|_| E::AdmTargetUnavailable)?;
    evidence
        .map(|Json(evidence)| {
            SignedPlacementSettlement::issue(evidence, signing_key).map_err(|_| E::AdmInternal)
        })
        .transpose()
}
