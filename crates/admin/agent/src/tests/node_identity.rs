use super::{channel::agent, policy_text, resign};
use crate::{policy::Policy, store::IdempotencyStore};
use oteryn_admin_contracts::{ErrorCode, Request, Status, WireError, parse_json, verify_signature};

#[tokio::test]
async fn node_identity_commands_are_unavailable_without_environment_activation()
-> Result<(), WireError> {
    let mut agent = agent()?;
    agent.config.nodes = vec!["node-moon".into()];
    // A permission policy alone does not enable the environment's issuer or executor.
    agent.policy = Policy::parse(&format!(
        r#"{}
[operations."node.enroll"]
min_risk_class = "R4"
allowed_permissions = ["game.node.admin"]
worlds = ["w-antica"]

[operations."node.remove"]
min_risk_class = "R4"
allowed_permissions = ["game.node.admin"]
worlds = ["w-antica"]
"#,
        policy_text()
    ))?;
    for (operation, fixture) in [
        (
            "node.enroll",
            include_bytes!(
                "../../../../../docs/contracts/admin-control/v1/fixtures/adm-g17/node.enroll.json"
            )
            .as_slice(),
        ),
        (
            "node.remove",
            include_bytes!(
                "../../../../../docs/contracts/admin-control/v1/fixtures/adm-g17/node.remove.json"
            )
            .as_slice(),
        ),
    ] {
        let fixture = parse_json(fixture)?;
        for phase in ["preview_request", "execution_request"] {
            let mut request: Request = serde_json::from_value(fixture[phase].clone())?;
            assert_eq!(request.operation, operation);
            request.signer_key_id = "platform-admin-signer-1".into();
            resign(&mut request)?;

            let response = agent
                .process(&request)
                .await
                .map_err(|code| format!("{operation} {phase} transport error: {code:?}"))?;
            assert_eq!(response.status, Status::Rejected);
            assert_eq!(response.request_id, request.request_id);
            assert_eq!(response.admin_operation_id, request.admin_operation_id);
            verify_signature(
                &response,
                &response.signature,
                &agent.signing_key.verifying_key(),
            )?;
            let error = response.error.ok_or("missing refusal")?;
            assert_eq!(error.code, ErrorCode::AdmUnknownOperation);
            assert!(!error.retryable);
            assert!(response.result.is_none());
            assert!(response.dry_run_preview.is_none());
            assert!(
                agent
                    .store
                    .lookup(&request.admin_operation_id)
                    .await
                    .map_err(|code| format!("receipt lookup error: {code:?}"))?
                    .is_none()
            );
        }
    }
    Ok(())
}
