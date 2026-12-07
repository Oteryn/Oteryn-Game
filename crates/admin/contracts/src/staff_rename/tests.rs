use crate::*;
use ed25519_dalek::VerifyingKey;
use serde_json::Value;
use std::{fs, path::Path};

fn fixture_root() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../docs/contracts/admin-control/v1")
}

fn read(path: &Path) -> Result<Value, WireError> {
    Ok(parse_json(&fs::read(path)?)?)
}

fn verifying_key(value: &Value) -> Result<VerifyingKey, WireError> {
    let bytes: [u8; 32] = URL_SAFE_NO_PAD
        .decode(value.as_str().ok_or("missing fixture key")?)?
        .try_into()
        .map_err(|_| "invalid fixture key size")?;
    Ok(VerifyingKey::from_bytes(&bytes)?)
}

#[test]
fn gpo_7_staff_rename_fixtures_match_closed_wire_and_signed_outcomes() -> Result<(), WireError> {
    let root = fixture_root().join("fixtures/gpo-7");
    let roster = read(&root.join("fixture-keys.json"))?;
    let request_key = verifying_key(&roster["request_public_key"])?;
    let response_key = verifying_key(&roster["result_public_key"])?;
    let mut parsed_preview = None;
    for name in ["preview", "execute"] {
        let request: Request =
            serde_json::from_value(read(&root.join(format!("{name}.request.json")))?)?;
        verify_signature(&request, &request.signature, &request_key)?;
        let NodeCommand::CharacterRenameStaff(params) = NodeCommand::decode(&request)
            .map_err(|e| format!("staff fixture must decode: {e:?}"))?
        else {
            return Err("unexpected staff command".into());
        };
        let value = read(&root.join(format!("{name}.result.json")))?;
        let response: Response = serde_json::from_value(value.clone())?;
        verify_signature(&response, &response.signature, &response_key)?;
        assert_eq!(response.status, Status::Succeeded);
        assert_eq!(response.request_id, request.request_id);
        assert_eq!(response.admin_operation_id, request.admin_operation_id);
        assert!(response.game_ledger_id.is_some());
        if request.dry_run {
            assert!(response.result.is_none());
            let preview = response.dry_run_preview.ok_or("missing preview")?;
            let proof = digest(&(
                "character.rename.staff/v1/preview",
                params.effect_intent(&request)?,
                &roster["game_grant_revision"],
                "Fixture Hero",
                &preview.effects,
            ))?;
            assert_eq!(preview.digest, proof);
            parsed_preview = Some(proof);
        } else {
            assert!(response.dry_run_preview.is_none());
            assert_eq!(params.preview_digest, parsed_preview);
            Operation::CharacterRenameStaff.validate_result(&value["result"])?;
            let mut expanded = value["result"].clone();
            expanded["unexpected"] = Value::Bool(true);
            assert!(
                Operation::CharacterRenameStaff
                    .validate_result(&expanded)
                    .is_err()
            );
        }
    }
    let mut count = 0;
    for file in fs::read_dir(root.join("refusals"))? {
        let file = file?;
        let value = read(&file.path())?;
        let response: Response = serde_json::from_value(value.clone())?;
        let error = response.error.ok_or("missing refusal")?;
        let code = value["error"]["code"].as_str().ok_or("missing code")?;
        verify_signature(&value, &response.signature, &response_key)?;
        assert_eq!(file.file_name(), format!("{code}.json").as_str());
        assert_eq!(error.retryable, error.code.retryable());
        assert!(response.result.is_none());
        assert!(response.dry_run_preview.is_none());
        assert_eq!(
            response.status,
            if error.code == ErrorCode::AdmExpired {
                Status::Expired
            } else {
                Status::Rejected
            }
        );
        count += 1;
    }
    assert_eq!(count, 22);
    Ok(())
}
