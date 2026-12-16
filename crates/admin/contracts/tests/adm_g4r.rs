use oteryn_admin_contracts::{
    ErrorCode, NodeAdminReply, NodeCommand, NodeResult, Operation, Request, WireError, parse_json,
};
use serde_json::{Value, json};
use std::{fs, path::Path};

fn sample(path: &str) -> Result<Value, WireError> {
    let root =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../docs/contracts/admin-control/v1");
    Ok(parse_json(&fs::read(root.join(path))?)?)
}

#[test]
fn adm_g4r_v1_payloads_use_the_production_node_decoder() -> Result<(), WireError> {
    for op in [
        Operation::PlayerMessage,
        Operation::WorldMotdSet,
        Operation::WorldSaveNow,
        Operation::WorldStateSet,
    ] {
        let stem = op.name();
        let fixture = sample(&format!("fixtures/adm-g4r/{stem}.json"))?;
        let original = sample(&format!("vectors/phase-2/{stem}-valid.json"))?;
        let mut request: Request = serde_json::from_value(original["request"].clone())?;

        assert_eq!(fixture["operation"], stem);
        assert_eq!(fixture["operation_version"], request.operation_version);
        assert_eq!(fixture["params"], request.params);
        assert_eq!(fixture["result"], original["result"]);

        let decoded = NodeCommand::decode(&request).map_err(|e| format!("{stem}: {e:?}"))?;
        assert_eq!(serde_json::to_value(decoded)?["operation"], stem);
        op.validate_result(&fixture["result"])?;

        request.params["unexpected"] = json!(true);
        assert!(matches!(
            NodeCommand::decode(&request),
            Err(ErrorCode::AdmInvalidParams)
        ));
        let mut extra_result = fixture["result"].clone();
        extra_result["unexpected"] = json!(true);
        assert!(op.validate_result(&extra_result).is_err(), "{stem}");
    }
    Ok(())
}

#[test]
fn adm_g4r_node_outcomes_round_trip_without_collapsing_uncertainty() -> Result<(), WireError> {
    let fixtures = sample("fixtures/adm-g4r/world.state.set.outcomes.json")?;
    let cases = fixtures.as_array().ok_or("expected node reply cases")?;
    assert_eq!(cases.len(), 8);
    for case in cases {
        let reply: NodeAdminReply = serde_json::from_value(case["reply"].clone())?;
        match &reply {
            NodeAdminReply::Completed { receipt } => {
                assert_eq!(receipt.result.operation(), Operation::WorldStateSet);
                assert_eq!(receipt.preview.is_some(), case["name"] == "preview");
                if let Some(preview) = &receipt.preview {
                    let NodeResult::WorldStateSet(result) = &receipt.result else {
                        return Err("expected a World state result".into());
                    };
                    assert_eq!(
                        preview.digest,
                        oteryn_admin_contracts::digest(&(
                            preview.effects[0].id.as_str(),
                            Option::<&str>::None,
                            result.state,
                            Vec::<(String, String)>::new(),
                        ))?
                    );
                }
            }
            NodeAdminReply::NotIssued { code } => {
                assert_eq!(case["retryable"], code.retryable());
            }
            NodeAdminReply::ReadFailed | NodeAdminReply::IssuedUnknown => {
                assert!(case.get("retryable").is_none());
            }
            NodeAdminReply::KickPreview { .. } => return Err("unexpected kick reply".into()),
            NodeAdminReply::MarketCancelPreview { .. } => {
                return Err("unexpected market reply".into());
            }
            NodeAdminReply::CharacterDisconnectPending
            | NodeAdminReply::CharacterDisconnectPreview { .. } => {
                return Err("unexpected character disconnect reply".into());
            }
        }
        assert_eq!(serde_json::to_value(reply)?, case["reply"]);
    }
    Ok(())
}
