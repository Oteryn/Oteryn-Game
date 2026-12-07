use super::*;
use crate::node_admin::NodeAdminConfig;

#[tokio::test]
async fn outfit_correction_stays_off_without_commit_authority_even_with_policy()
-> Result<(), WireError> {
    let request: Request = serde_json::from_slice(include_bytes!(
        "../../../../../docs/contracts/admin-control/v1/fixtures/gpo-8/request.json"
    ))?;
    let world = request.target.world_id.as_deref().ok_or("fixture world")?;
    let mut agent = channel::agent()?;
    agent.policy = Policy::parse(&format!(
        r#"{}
[operations."character.outfit.correct"]
min_risk_class = "R2"
allowed_permissions = ["game.player.outfit.correct"]
worlds = ["{world}"]
"#,
        policy_text(),
    ))?;
    agent.config.worlds.push(world.into());
    agent.config.node_admin = Some(NodeAdminConfig {
        socket_path: "/run/oteryn/gpo8-disabled.sock".into(),
        world_id: world.into(),
        node_id: "019a5620-0000-7000-8000-000000000841".into(),
        node_uid: 60_001,
    });
    let result = agent
        .process(&request)
        .await
        .map_err(|error| format!("{error:?}"))?;
    assert_eq!(result.status, Status::Rejected);
    assert_eq!(
        result.error.map(|error| error.code),
        Some(ErrorCode::AdmUnknownOperation)
    );
    assert!(result.result.is_none());
    Ok(())
}
