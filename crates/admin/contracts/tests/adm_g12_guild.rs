use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use ed25519_dalek::VerifyingKey;
use oteryn_admin_contracts::{
    NodeCommand, Operation, Request, RiskClass, WireError, parse_json, signed_bytes,
    verify_signature,
};
use serde_json::json;

#[test]
fn guild_rename_v1_pins_the_signed_request_and_closed_result() -> Result<(), WireError> {
    let vector = parse_json(include_bytes!(
        "../../../../docs/contracts/admin-control/v1/fixtures/adm-g12/guild.rename.request.json"
    ))?;
    let mut request: Request = serde_json::from_value(vector["request"].clone())?;
    let key: [u8; 32] = URL_SAFE_NO_PAD
        .decode(
            vector["trusted_signers"][0]["public_key"]
                .as_str()
                .ok_or("missing Guild signer")?,
        )?
        .try_into()
        .map_err(|_| "invalid Guild signer length")?;
    assert_eq!(
        json!(String::from_utf8(signed_bytes(&request)?)?),
        vector["canonical_signed_utf8"]
    );
    verify_signature(
        &request,
        &request.signature,
        &VerifyingKey::from_bytes(&key)?,
    )?;
    assert_eq!(Operation::GuildRename.minimum(), RiskClass::R3);
    assert_eq!(Operation::GuildRename.permission(), "game.player.manage");
    assert!(matches!(
        NodeCommand::decode(&request),
        Ok(NodeCommand::GuildRename(_))
    ));

    request.params["name"] = json!("Invalid123");
    assert!(NodeCommand::decode(&request).is_err());
    let mut result = parse_json(include_bytes!(
        "../../../../docs/contracts/admin-control/v1/fixtures/adm-g12/guild.rename.result.json"
    ))?;
    Operation::GuildRename.validate_result(&result)?;
    result["unknown"] = json!(true);
    assert!(Operation::GuildRename.validate_result(&result).is_err());
    Ok(())
}

#[test]
fn guild_member_remove_v1_pins_the_signed_request_and_closed_result() -> Result<(), WireError> {
    let vector = parse_json(include_bytes!(
        "../../../../docs/contracts/admin-control/v1/fixtures/adm-g12/guild.member.remove.request.json"
    ))?;
    let mut request: Request = serde_json::from_value(vector["request"].clone())?;
    let key: [u8; 32] = URL_SAFE_NO_PAD
        .decode(
            vector["trusted_signers"][0]["public_key"]
                .as_str()
                .ok_or("missing Guild signer")?,
        )?
        .try_into()
        .map_err(|_| "invalid Guild signer length")?;
    assert_eq!(
        json!(String::from_utf8(signed_bytes(&request)?)?),
        vector["canonical_signed_utf8"]
    );
    verify_signature(
        &request,
        &request.signature,
        &VerifyingKey::from_bytes(&key)?,
    )?;
    let op = Operation::GuildMemberRemove;
    assert_eq!(op.minimum(), RiskClass::R3);
    assert_eq!(op.permission(), "game.player.manage");
    assert!(matches!(
        NodeCommand::decode(&request),
        Ok(NodeCommand::GuildMemberRemove(_))
    ));
    request.target.character_id = Some("not-a-character".into());
    assert!(NodeCommand::decode(&request).is_err());
    let mut result = parse_json(include_bytes!(
        "../../../../docs/contracts/admin-control/v1/fixtures/adm-g12/guild.member.remove.result.json"
    ))?;
    op.validate_result(&result)?;
    result["removed_rank"] = json!(1);
    assert!(op.validate_result(&result).is_err());
    result["removed_rank"] = json!(2);
    result["extra"] = json!(true);
    assert!(op.validate_result(&result).is_err());
    Ok(())
}

#[test]
fn guild_disband_v1_pins_the_signed_plan_and_pending_result() -> Result<(), WireError> {
    use oteryn_admin_contracts::{GuildDisbandImpact, GuildDisbandParams};

    let vector = parse_json(include_bytes!(
        "../../../../docs/contracts/admin-control/v1/fixtures/adm-g12/guild.disband.request.json"
    ))?;
    let request: Request = serde_json::from_value(vector["request"].clone())?;
    let key: [u8; 32] = URL_SAFE_NO_PAD
        .decode(
            vector["trusted_signers"][0]["public_key"]
                .as_str()
                .ok_or("missing Guild signer")?,
        )?
        .try_into()
        .map_err(|_| "invalid Guild signer length")?;
    assert_eq!(
        json!(String::from_utf8(signed_bytes(&request)?)?),
        vector["canonical_signed_utf8"]
    );
    verify_signature(
        &request,
        &request.signature,
        &VerifyingKey::from_bytes(&key)?,
    )?;
    let NodeCommand::GuildDisband(params) =
        NodeCommand::decode(&request).map_err(|code| format!("{code:?}"))?
    else {
        return Err("missing Guild disband command".into());
    };
    let planned = parse_json(include_bytes!(
        "../../../../docs/contracts/admin-control/v1/fixtures/adm-g12/guild.disband.plan.json"
    ))?;
    let impact: GuildDisbandImpact = serde_json::from_value(planned["impact"].clone())?;
    let world = request
        .target
        .world_id
        .as_deref()
        .ok_or("missing Guild world")?;
    let plan = params.plan(world, &impact)?;
    assert_eq!(serde_json::to_value(&plan)?, planned["plan"]);
    assert_eq!(plan.digest()?, params.plan_digest);
    let mut invalid = request.params.clone();
    invalid["stage_ids"][1] = invalid["stage_ids"][0].clone();
    let invalid: GuildDisbandParams = serde_json::from_value(invalid)?;
    assert!(invalid.plan(world, &impact).is_err());
    let mut result = parse_json(include_bytes!(
        "../../../../docs/contracts/admin-control/v1/fixtures/adm-g12/guild.disband.result.json"
    ))?;
    Operation::GuildDisband.validate_result(&result)?;
    result["extra"] = json!(true);
    assert!(Operation::GuildDisband.validate_result(&result).is_err());
    Ok(())
}
