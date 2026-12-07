use super::{channel::agent, *};
use crate::{config::NodeAdminConfig, policy::OperationPolicy};
use std::path::PathBuf;

#[tokio::test]
async fn gpo_7_agent_routes_only_scoped_and_valid_staff_rename() -> Result<(), WireError> {
    let request: Request = serde_json::from_str(include_str!(
        "../../../../../docs/contracts/admin-control/v1/fixtures/gpo-7/preview.request.json"
    ))?;
    let world = request.target.world_id.clone().ok_or("missing World")?;
    let mut agent = agent()?;
    agent.config.worlds = vec![world.clone()];
    agent.config.node_admin = Some(NodeAdminConfig {
        socket_path: PathBuf::from("/dev/null"),
        world_id: world.clone(),
        node_id: world.clone(),
        node_uid: 100,
    });
    let before_enable = agent
        .process(&request)
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(
        before_enable.error.map(|e| e.code),
        Some(ErrorCode::AdmUnknownOperation)
    );

    agent.policy.operations.insert(
        request.operation.clone(),
        OperationPolicy {
            min_risk_class: RiskClass::R3,
            allowed_permissions: [request.actor.permission.clone()].into(),
            worlds: [world].into(),
        },
    );
    let routed = agent
        .process(&request)
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(
        routed.error.map(|e| e.code),
        Some(ErrorCode::AdmTargetUnavailable)
    );

    for (index, (change, code)) in [
        (
            json!({"params": {"unexpected": true}}),
            ErrorCode::AdmInvalidParams,
        ),
        (
            json!({"expires_at": request.issued_at}),
            ErrorCode::AdmExpired,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let mut raw = serde_json::to_value(&request)?;
        for (field, value) in change.as_object().ok_or("invalid test edit")? {
            raw[field] = value.clone();
        }
        let mut rejected: Request = serde_json::from_value(raw)?;
        rejected.nonce = URL_SAFE_NO_PAD.encode([index as u8 + 1; 16]);
        resign(&mut rejected)?;
        assert_eq!(
            agent
                .process(&rejected)
                .await
                .map_err(|e| format!("{e:?}"))?
                .error
                .map(|e| e.code),
            Some(code)
        );
    }
    Ok(())
}
