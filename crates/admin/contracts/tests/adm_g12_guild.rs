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
