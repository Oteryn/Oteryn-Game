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

#[test]
fn gpo_7_agent_signs_terminal_receipts_and_keeps_uncertain_delivery_open() -> Result<(), WireError>
{
    std::thread::Builder::new()
        .name("gpo-7-agent-socket".into())
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(check_node_outcomes())
        })?
        .join()
        .map_err(|_| "staff rename agent socket thread panicked")?
}

async fn check_node_outcomes() -> Result<(), WireError> {
    let execute: Request = serde_json::from_str(include_str!(
        "../../../../../docs/contracts/admin-control/v1/fixtures/gpo-7/execute.request.json"
    ))?;
    let preview: Request = serde_json::from_str(include_str!(
        "../../../../../docs/contracts/admin-control/v1/fixtures/gpo-7/preview.request.json"
    ))?;
    let succeeded: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../docs/contracts/admin-control/v1/fixtures/gpo-7/execute.result.json"
    ))?;
    let planned: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../docs/contracts/admin-control/v1/fixtures/gpo-7/preview.result.json"
    ))?;

    for (request, fixture) in [(&preview, &planned), (&execute, &succeeded)] {
        let node_reply = json!({
            "outcome": "completed",
            "receipt": {
                "ledger_id": fixture["game_ledger_id"],
                "request_id": request.request_id,
                "operation_id": request.admin_operation_id,
                "completed_at": fixture["completed_at"],
                "preview": fixture["dry_run_preview"],
                "result": {"operation": request.operation, "result": succeeded["result"]},
            }
        });
        let response = through_socket(request, &node_reply)
            .await?
            .map_err(|e| format!("expected signed receipt, got {e:?}"))?;
        verify_signature(&response, &response.signature, &key().verifying_key())?;
        let response = serde_json::to_value(response)?;
        for field in [
            "request_id",
            "admin_operation_id",
            "status",
            "error",
            "result",
            "dry_run_preview",
            "game_ledger_id",
            "effective_revision",
            "progress",
            "completed_at",
        ] {
            assert_eq!(response[field], fixture[field], "{field}");
        }
    }

    for code in [
        ErrorCode::AdmIdempotencyConflict,
        ErrorCode::AdmPreviewStale,
        ErrorCode::AdmTargetUnavailable,
        ErrorCode::CharCmdNameUnavailable,
    ] {
        let reply = json!({"outcome":"not_issued","code":code});
        let response = through_socket(&execute, &reply)
            .await?
            .map_err(|e| format!("expected proven refusal, got {e:?}"))?;
        verify_signature(&response, &response.signature, &key().verifying_key())?;
        assert_eq!(response.status, Status::Rejected);
        assert!(response.result.is_none());
        assert_eq!(response.error.map(|error| error.code), Some(code));
    }

    for outcome in ["read_failed", "issued_unknown"] {
        let response = through_socket(&execute, &json!({"outcome":outcome})).await?;
        assert!(matches!(response, Err(ErrorCode::AdmTargetUnavailable)));
    }
    Ok(())
}

async fn through_socket(
    request: &Request,
    reply: &serde_json::Value,
) -> Result<Result<Response, ErrorCode>, WireError> {
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::{UnixListener, UnixStream},
    };
    struct SocketPath(PathBuf);
    impl Drop for SocketPath {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    let socket =
        SocketPath(std::env::temp_dir().join(format!("gpo-7-{}.sock", uuid::Uuid::now_v7())));
    let listener = UnixListener::bind(&socket.0)?;
    let (peer, _other) = UnixStream::pair()?;
    let world = request.target.world_id.clone().ok_or("missing World")?;
    let mut agent = agent()?;
    agent.config.worlds = vec![world.clone()];
    agent.config.node_admin = Some(NodeAdminConfig {
        socket_path: socket.0.clone(),
        world_id: world.clone(),
        node_id: uuid::Uuid::now_v7().to_string(),
        node_uid: peer.peer_cred()?.uid(),
    });
    agent.policy.operations.insert(
        request.operation.clone(),
        OperationPolicy {
            min_risk_class: RiskClass::R3,
            allowed_permissions: [request.actor.permission.clone()].into(),
            worlds: [world].into(),
        },
    );

    let (response, ()) = tokio::time::timeout(std::time::Duration::from_secs(3), async {
        tokio::try_join!(
            async { Ok::<_, WireError>(agent.process(request).await) },
            async {
                let (mut stream, _) = listener.accept().await?;
                let size = stream.read_u32().await? as usize;
                assert!(size <= NODE_ADMIN_MAX_FRAME);
                let mut frame = vec![0; size];
                stream.read_exact(&mut frame).await?;
                let forwarded: NodeAdminRequest = serde_json::from_value(parse_json(&frame)?)?;
                assert_eq!(signed_bytes(&forwarded.request)?, signed_bytes(request)?);
                let body = serde_json::to_vec(reply)?;
                stream.write_u32(u32::try_from(body.len())?).await?;
                stream.write_all(&body).await?;
                Ok::<_, WireError>(())
            },
        )
    })
    .await??;
    Ok(response)
}
