use super::*;

#[test]
fn offline_mute_apply_and_revoke_encode_for_enforcement_owner() -> Result<(), &'static str> {
    let mut request = WorldRequest {
        version: 1,
        operation_id: "0193f0c2-0000-7000-8000-000000000001".into(),
        world_id: "0193f0c2-0000-7000-8000-000000000002".into(),
        deployment: "test:0193f0c2-0000-7000-8000-000000000009".into(),
        operator: "game_control".into(),
        reason: "tested moderation decision".into(),
        action: WorldAction::Status,
    };
    let mut sanction = SanctionRequest {
        profile: SanctionProfile::Mute,
        account: Some("0193f0c2-0000-7000-8000-000000000003".into()),
        character: Some("0193f0c2-0000-7000-8000-000000000004".into()),
        stream: "0193f0c2-0000-7000-8000-000000000005".into(),
        revision: 1,
        prior: None,
        start: Some(1_730_000_000_000),
        end: Some(1_730_000_060_000),
        mute_policy: Some(1),
        mute_reason_code: Some(1),
    };
    for intent in [Intent::Apply, Intent::Revoke] {
        if intent == Intent::Revoke {
            request.operation_id = "0193f0c2-0000-7000-8000-000000000006".into();
            sanction.revision = 2;
            sanction.prior = Some(1);
            sanction.start = None;
            sanction.end = None;
        }
        assert!(sanction.is_valid());
        let command = mute_command(&request, &sanction)
            .map_err(|_| "valid offline mute")?
            .ok_or("command")?;
        let bytes = command.encode().ok_or("owner encoding")?;
        let parsed = Command::parse(&bytes).ok_or("owner parsing")?;
        assert_eq!(parsed.intent, intent);
        assert_eq!(parsed.prior_decision_revision, sanction.prior);
        assert_eq!(parsed.operation_id, request.operation_id);
        assert_eq!(parsed.audit_ref, request.operation_id);
    }
    Ok(())
}
