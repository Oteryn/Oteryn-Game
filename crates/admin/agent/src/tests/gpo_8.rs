use super::*;
use crate::node_admin::NodeAdminConfig;

#[tokio::test]
async fn outfit_correction_stays_off_without_environment_policy() -> Result<(), WireError> {
    let request: Request = serde_json::from_slice(include_bytes!(
        "../../../../../docs/contracts/admin-control/v1/fixtures/gpo-8/request.json"
    ))?;
    let world = request.target.world_id.as_deref().ok_or("fixture world")?;
    let mut agent = channel::agent()?;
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

#[test]
fn outfit_correction_routes_opted_in_request_and_preserves_socket_receipt() -> Result<(), WireError>
{
    with_outfit_socket(None)
}

#[test]
fn outfit_correction_forwards_typed_native_socket_refusal() -> Result<(), WireError> {
    with_outfit_socket(Some(ErrorCode::AppearanceStateBusy))
}

fn with_outfit_socket(refusal: Option<ErrorCode>) -> Result<(), WireError> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async {
                    tokio::time::timeout(
                        std::time::Duration::from_secs(10),
                        socket_round_trip(refusal),
                    )
                    .await?
                })
        })?
        .join()
        .map_err(|_| "outfit correction socket worker panicked")?
}

async fn socket_round_trip(refusal: Option<ErrorCode>) -> Result<(), WireError> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::{UnixListener, UnixStream};

    struct SocketPath(std::path::PathBuf);
    impl Drop for SocketPath {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }
    let request: Request = serde_json::from_slice(include_bytes!(
        "../../../../../docs/contracts/admin-control/v1/fixtures/gpo-8/request.json"
    ))?;
    let success: Response = serde_json::from_slice(include_bytes!(
        "../../../../../docs/contracts/admin-control/v1/fixtures/gpo-8/succeeded.json"
    ))?;
    let Some(OperationResult::CharacterOutfitCorrect(look)) = success.result else {
        return Err("fixture outfit result".into());
    };
    let world = request.target.world_id.as_deref().ok_or("fixture World")?;
    let path =
        SocketPath(std::env::temp_dir().join(format!("adm-outfit-{}.sock", uuid::Uuid::now_v7())));
    let listener = UnixListener::bind(&path.0)?;
    let (peer, _other) = UnixStream::pair()?;
    let mut agent = channel::agent()?;
    agent.config.worlds = vec![world.into()];
    let node = uuid::Uuid::now_v7().to_string();
    agent.config.nodes = vec![node.clone()];
    agent.config.node_admin = Some(NodeAdminConfig {
        socket_path: path.0.clone(),
        world_id: world.into(),
        node_id: node,
        node_uid: peer.peer_cred()?.uid(),
    });
    let operation = Operation::CharacterOutfitCorrect;
    agent.policy.operations.insert(
        operation.name().into(),
        crate::policy::OperationPolicy {
            min_risk_class: operation.minimum(),
            allowed_permissions: [operation.permission().into()].into(),
            worlds: [world.into()].into(),
        },
    );
    let reply = match refusal {
        Some(code) => NodeAdminReply::NotIssued { code },
        None => NodeAdminReply::Completed {
            receipt: Box::new(NodeReceipt {
                ledger_id: success.game_ledger_id.clone().ok_or("fixture ledger")?,
                request_id: request.request_id.clone(),
                operation_id: request.admin_operation_id.clone(),
                completed_at: success
                    .completed_at
                    .clone()
                    .ok_or("fixture completion time")?,
                preview: None,
                preview_revision: None,
                result: NodeResult::CharacterOutfitCorrect(look.clone()),
            }),
        },
    };
    let serve = async {
        let (mut stream, _) = listener.accept().await?;
        let length = usize::try_from(stream.read_u32().await?)?;
        if length > NODE_ADMIN_MAX_FRAME {
            return Err::<(), WireError>("outfit request exceeded maximum frame".into());
        }
        let mut bytes = vec![0; length];
        stream.read_exact(&mut bytes).await?;
        let envelope: NodeAdminRequest = serde_json::from_slice(&bytes)?;
        assert_eq!(signed_bytes(&envelope.request)?, signed_bytes(&request)?);
        assert_eq!(envelope.request.signature, request.signature);
        let bytes = serde_json::to_vec(&reply)?;
        stream.write_u32(u32::try_from(bytes.len())?).await?;
        stream.write_all(&bytes).await?;
        Ok(())
    };
    let (served, result) = tokio::join!(serve, agent.process(&request));
    served?;
    let response = result.map_err(|error| format!("{error:?}"))?;
    if let Some(code) = refusal {
        assert_eq!(response.status, Status::Rejected);
        let error = response.error.ok_or("expected native refusal")?;
        assert_eq!(error.code, code);
        assert!(error.retryable);
        assert!(response.result.is_none());
        return Ok(());
    }
    assert_eq!(response.status, Status::Succeeded);
    assert_eq!(response.game_ledger_id, success.game_ledger_id);
    assert_eq!(response.completed_at, success.completed_at);
    assert!(
        matches!(response.result, Some(OperationResult::CharacterOutfitCorrect(result)) if result == look)
    );
    Ok(())
}
