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
