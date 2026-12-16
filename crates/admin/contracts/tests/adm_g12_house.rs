use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use ed25519_dalek::VerifyingKey;
use oteryn_admin_contracts::{
    HouseModerationImpact, NodeCommand, Operation, Request, RiskClass, WireError, parse_json,
    signed_bytes, verify_signature,
};
use serde_json::json;

macro_rules! vector {
    ($op:literal, $ty:literal) => {
        include_bytes!(concat!(
            "../../../../docs/contracts/admin-control/v1/fixtures/adm-g12/",
            $op,
            ".",
            $ty,
            ".json"
        ))
        .as_slice()
    };
}

#[test]
fn house_moderation_v1_pins_all_signed_intents_plans_and_closed_results() -> Result<(), WireError> {
    for (op, request, planned, result) in [
        (
            Operation::HouseEvict,
            vector!("house.evict", "request"),
            vector!("house.evict", "plan"),
            vector!("house.evict", "result"),
        ),
        (
            Operation::HouseReset,
            vector!("house.reset", "request"),
            vector!("house.reset", "plan"),
            vector!("house.reset", "result"),
        ),
        (
            Operation::HouseTransfer,
            vector!("house.transfer", "request"),
            vector!("house.transfer", "plan"),
            vector!("house.transfer", "result"),
        ),
    ] {
        let vector = parse_json(request)?;
        let mut request: Request = serde_json::from_value(vector["request"].clone())?;
        let key: [u8; 32] = URL_SAFE_NO_PAD
            .decode(
                vector["trusted_signers"][0]["public_key"]
                    .as_str()
                    .ok_or("missing House signer")?,
            )?
            .try_into()
            .map_err(|_| "invalid House signer length")?;
        assert_eq!(
            json!(String::from_utf8(signed_bytes(&request)?)?),
            vector["canonical_signed_utf8"]
        );
        verify_signature(
            &request,
            &request.signature,
            &VerifyingKey::from_bytes(&key)?,
        )?;
        let params = match NodeCommand::decode(&request).map_err(|code| format!("{code:?}"))? {
            NodeCommand::HouseEvict(params) | NodeCommand::HouseReset(params) => params,
            NodeCommand::HouseTransfer(params) => params.into(),
            _ => return Err("unexpected House moderation operation".into()),
        };
        assert_eq!(op.minimum(), RiskClass::R3);
        assert_eq!(op.permission(), "game.player.manage");
        let plan = parse_json(planned)?;
        let impact: HouseModerationImpact = serde_json::from_value(plan["impact"].clone())?;
        let artifact = params.plan(&impact)?;
        assert_eq!(serde_json::to_value(&artifact)?, plan["plan"]);
        assert_eq!(artifact.digest()?, params.plan_digest);
        request.params["house_key"] = json!("another World");
        assert!(NodeCommand::decode(&request).is_err());
        let mut result = parse_json(result)?;
        op.validate_result(&result)?;
        result["unexpected"] = json!(true);
        assert!(op.validate_result(&result).is_err());
    }
    Ok(())
}

#[test]
fn moderation_planning_reads_pin_current_owner_and_plan_inputs() -> Result<(), WireError> {
    for (op, signed, result) in [
        (
            Operation::GuildGet,
            vector!("guild.get", "request"),
            vector!("guild.get", "result"),
        ),
        (
            Operation::HouseGet,
            vector!("house.get", "request"),
            vector!("house.get", "result"),
        ),
    ] {
        let vector = parse_json(signed)?;
        let request: Request = serde_json::from_value(vector["request"].clone())?;
        let key: [u8; 32] = URL_SAFE_NO_PAD
            .decode(
                vector["trusted_signers"][0]["public_key"]
                    .as_str()
                    .ok_or("missing plan signer")?,
            )?
            .try_into()
            .map_err(|_| "invalid plan signer length")?;
        verify_signature(
            &request,
            &request.signature,
            &VerifyingKey::from_bytes(&key)?,
        )?;
        assert_eq!(op.name(), request.operation);
        assert_eq!(op.minimum(), RiskClass::R1);
        op.validate_target(&request.target)?;
        op.validate_versioned_params(1, &request.params)?;
        let mut value = parse_json(result)?;
        op.validate_result(&value)?;
        value["extra"] = json!(true);
        assert!(op.validate_result(&value).is_err());
    }
    Ok(())
}
