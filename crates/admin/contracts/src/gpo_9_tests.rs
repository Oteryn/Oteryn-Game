use super::{
    ConfiscationParams, ConfiscationPreview, ErrorCode, Request, WireError, digest,
    verify_signature,
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use ed25519_dalek::VerifyingKey;
use serde_json::{Value, json};

const REQUEST: &str =
    include_str!("../../../../docs/contracts/admin-control/v1/fixtures/gpo-9/request.json");
const PREVIEW: &str =
    include_str!("../../../../docs/contracts/admin-control/v1/fixtures/gpo-9/preview.json");
const SNAPSHOT: &str =
    include_str!("../../../../docs/contracts/admin-control/v1/fixtures/gpo-9/snapshot.json");

#[test]
fn confiscation_wire_refuses_unknown_fields_and_out_of_range_stacks() -> Result<(), WireError> {
    let request: Request = serde_json::from_str(REQUEST)?;
    let mut params = request.params;
    assert!(ConfiscationParams::decode(&params).is_ok());
    for quantity in [0, 101] {
        params["quantity"] = json!(quantity);
        assert_eq!(
            ConfiscationParams::decode(&params).err(),
            Some(ErrorCode::AdmLimitExceeded)
        );
    }
    params["quantity"] = json!(100);
    params["world_id"] = json!(request.target.world_id);
    assert_eq!(
        ConfiscationParams::decode(&params).err(),
        Some(ErrorCode::AdmInvalidParams)
    );
    Ok(())
}

#[test]
fn confiscation_wire_fixture_pins_signature_and_exact_preview_binding() -> Result<(), WireError> {
    let request: Request = serde_json::from_str(REQUEST)?;
    let preview: ConfiscationPreview = serde_json::from_str(PREVIEW)?;
    let snapshot: Value = serde_json::from_str(SNAPSHOT)?;
    let bytes: [u8; 32] = URL_SAFE_NO_PAD
        .decode(
            snapshot["signer_public_key"]
                .as_str()
                .ok_or("missing test key")?,
        )?
        .try_into()
        .map_err(|_| "wrong test key size")?;
    verify_signature(
        &request,
        &request.signature,
        &VerifyingKey::from_bytes(&bytes)?,
    )?;
    let observation = &snapshot["inventory_revision_input"];
    assert_eq!(digest(observation)?, preview.inventory_revision);
    assert_eq!(
        request.params["expected_inventory_revision"],
        preview.inventory_revision
    );
    assert_eq!(
        digest(&(
            &request.operation,
            request.operation_version,
            &request.actor.admin_id,
            &request.target,
            &request.reason,
            &request.params,
            &snapshot["lease_generation"],
            &observation[6][0],
            &preview.preview.effects
        ))?,
        preview.preview.digest
    );
    let mut response: Value = serde_json::from_str(PREVIEW)?;
    response["new_field"] = json!(true);
    assert!(serde_json::from_value::<ConfiscationPreview>(response).is_err());
    Ok(())
}

#[test]
fn item_correction_wire_registers_both_requests_and_closes_versioned_inventory()
-> Result<(), WireError> {
    let confiscation: Request = serde_json::from_str(REQUEST)?;
    let compensation: Request = serde_json::from_str(include_str!(
        "../../../../docs/contracts/admin-control/v1/fixtures/gpo-9/compensation.request.json",
    ))?;
    assert!(matches!(
        super::NodeCommand::decode(&confiscation),
        Ok(super::NodeCommand::CharacterItemConfiscate(_))
    ));
    assert!(matches!(
        super::NodeCommand::decode(&compensation),
        Ok(super::NodeCommand::CharacterItemCompensate(_))
    ));
    let mut invalid = confiscation;
    invalid.target.account_ref = None;
    assert!(matches!(
        super::NodeCommand::decode(&invalid),
        Err(ErrorCode::AdmInvalidParams)
    ));
    let lookup = json!({"kind":"compensation","loss_id":compensation.params["loss_id"]});
    assert!(
        super::Operation::PlayerInventoryGet
            .validate_versioned_params(1, &lookup)
            .is_err()
    );
    super::Operation::PlayerInventoryGet.validate_versioned_params(2, &lookup)?;
    Ok(())
}

#[test]
fn item_correction_wire_pins_signed_canonical_previews_and_terminal_receipts()
-> Result<(), WireError> {
    macro_rules! fixture {
        ($name:literal) => {
            include_str!(concat!(
                "../../../../docs/contracts/admin-control/v1/fixtures/gpo-9/",
                $name
            ))
        };
    }
    let public: Value = serde_json::from_str(fixture!("result-signer.json"))?;
    let bytes: [u8; 32] = URL_SAFE_NO_PAD
        .decode(
            public["ed25519_public_key"]
                .as_str()
                .ok_or("missing Game result key")?,
        )?
        .try_into()
        .map_err(|_| "wrong Game result key size")?;
    let key = VerifyingKey::from_bytes(&bytes)?;
    let requester = ed25519_dalek::SigningKey::from_bytes(&[9; 32]).verifying_key();
    for (preview, execution, conflict, projected, committed, refused) in [
        (
            fixture!("compensation.canonical-preview.json"),
            fixture!("compensation.execute.request.json"),
            fixture!("compensation.conflict.request.json"),
            fixture!("compensation.preview.response.json"),
            fixture!("compensation.committed.response.json"),
            fixture!("compensation.refused.responses.json"),
        ),
        (
            fixture!("confiscation.canonical-preview.json"),
            fixture!("confiscation.execute.request.json"),
            fixture!("confiscation.conflict.request.json"),
            fixture!("confiscation.preview.response.json"),
            fixture!("confiscation.committed.response.json"),
            fixture!("confiscation.refused.responses.json"),
        ),
    ] {
        let preview: super::EffectPreview<super::ItemCorrectionPreviewImpact> =
            serde_json::from_str(preview)?;
        let execution: Request = serde_json::from_str(execution)?;
        let conflict: Request = serde_json::from_str(conflict)?;
        verify_signature(&execution, &execution.signature, &requester)?;
        verify_signature(&conflict, &conflict.signature, &requester)?;
        assert_eq!(conflict.admin_operation_id, execution.admin_operation_id);
        assert_ne!(conflict.request_id, execution.request_id);
        assert_eq!(
            preview.require_match(&conflict),
            Err(super::ErrorCode::AdmPreviewStale)
        );
        assert_eq!(preview.digest()?, execution.params["preview_digest"]);
        assert!(preview.require_match(&execution).is_ok());
        let projected: super::Response = serde_json::from_str(projected)?;
        let committed: super::Response = serde_json::from_str(committed)?;
        for receipt in [&projected, &committed] {
            verify_signature(receipt, &receipt.signature, &key)?;
            assert_eq!(receipt.status, super::Status::Succeeded);
            assert!(receipt.game_ledger_id.is_some());
        }
        assert_eq!(
            projected
                .dry_run_preview
                .ok_or("missing typed preview")?
                .digest,
            preview.digest()?
        );
        assert_eq!(committed.admin_operation_id, execution.admin_operation_id);
        let mut found_conflict = false;
        for refusal in serde_json::from_str::<Vec<super::Response>>(refused)? {
            verify_signature(&refusal, &refusal.signature, &key)?;
            assert!(matches!(
                refusal.status,
                super::Status::Rejected | super::Status::Expired
            ));
            assert!(refusal.game_ledger_id.is_some());
            assert!(refusal.result.is_none());
            if refusal.error.as_ref().map(|error| error.code)
                == Some(super::ErrorCode::AdmIdempotencyConflict)
            {
                assert_eq!(refusal.request_id, conflict.request_id);
                assert_eq!(refusal.admin_operation_id, conflict.admin_operation_id);
                found_conflict = true;
            }
        }
        assert!(found_conflict);
    }
    Ok(())
}
