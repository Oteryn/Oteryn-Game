use super::*;
use crate::config::NodeAdminConfig;
use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{UnixListener, UnixStream};

const PREVIEW: &str = include_str!(
    "../../../../../../docs/contracts/admin-control/v1/fixtures/gpo-5/request.preview.json"
);
const EXECUTE: &str = include_str!(
    "../../../../../../docs/contracts/admin-control/v1/fixtures/gpo-5/request.execute.json"
);

fn request_from(wire: &str) -> Result<Request, WireError> {
    let mut r: Request = serde_json::from_str(wire)?;
    let baseline = request()?;
    r.issued_at = baseline.issued_at.clone();
    r.expires_at = baseline.expires_at;
    r.actor.step_up_at = Some(baseline.issued_at);
    r.signer_key_id = baseline.signer_key_id;
    resign(&mut r)?;
    Ok(r)
}

struct SocketPath(std::path::PathBuf);
impl Drop for SocketPath {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

type RescueAgent = Agent<FakeTransport, MemoryStore, FixedClock>;

fn routed(request: &Request) -> Result<(RescueAgent, UnixListener, SocketPath), WireError> {
    let path =
        SocketPath(std::env::temp_dir().join(format!("rescue-{}.sock", uuid::Uuid::now_v7())));
    let listener = UnixListener::bind(&path.0)?;
    let (peer, _other) = UnixStream::pair()?;
    let world = request.target.world_id.clone().ok_or("missing world")?;
    let mut agent = agent()?;
    agent.config.worlds = vec![world.clone()];
    agent.config.node_admin = Some(NodeAdminConfig {
        socket_path: path.0.clone(),
        world_id: world.clone(),
        node_id: uuid::Uuid::now_v7().to_string(),
        node_uid: peer.peer_cred()?.uid(),
    });
    Ok((agent, listener, path))
}

fn enable(agent: &mut RescueAgent, r: &Request) -> Result<(), WireError> {
    agent.policy.operations.insert(
        r.operation.clone(),
        crate::policy::OperationPolicy {
            min_risk_class: RiskClass::R3,
            allowed_permissions: [CHARACTER_RESCUE_PERMISSION.into()].into(),
            worlds: [r.target.world_id.clone().ok_or("missing world")?].into(),
        },
    );
    Ok(())
}

fn receipt(r: &Request) -> Result<NodeReceipt, WireError> {
    let result: Value = serde_json::from_str(include_str!(
        "../../../../../../docs/contracts/admin-control/v1/fixtures/gpo-5/result.succeeded.json"
    ))?;
    let preview: Response = serde_json::from_str(include_str!(
        "../../../../../../docs/contracts/admin-control/v1/fixtures/gpo-5/result.preview.json"
    ))?;
    Ok(NodeReceipt {
        ledger_id: uuid::Uuid::now_v7().to_string(),
        request_id: r.request_id.clone(),
        operation_id: r.admin_operation_id.clone(),
        completed_at: r.issued_at.clone(),
        preview: preview.dry_run_preview.filter(|_| r.dry_run),
        preview_revision: None,
        result: NodeResult::CharacterRescueTeleport(serde_json::from_value(
            result["result"].clone(),
        )?),
    })
}

async fn reply(
    listener: &UnixListener,
    request: &Request,
    outcome: NodeAdminReply,
) -> Result<(), WireError> {
    let (mut socket, _) = listener.accept().await?;
    let length = socket.read_u32().await? as usize;
    assert!(length <= NODE_ADMIN_MAX_FRAME);
    let mut bytes = vec![0; length];
    socket.read_exact(&mut bytes).await?;
    let sent: NodeAdminRequest = serde_json::from_value(parse_json(&bytes)?)?;
    assert_eq!(sent.request.signature, request.signature);
    let bytes = serde_json::to_vec(&outcome)?;
    socket.write_u32(u32::try_from(bytes.len())?).await?;
    socket.write_all(&bytes).await?;
    Ok(())
}

fn on_connection_thread(
    run: impl FnOnce() -> Result<(), WireError> + Send + 'static,
) -> Result<(), WireError> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(run)?
        .join()
        .map_err(|_| "rescue connection test panicked")?
}

#[test]
fn character_rescue_defaults_off_and_rejects_bad_input_and_an_expired_window()
-> Result<(), WireError> {
    on_connection_thread(|| {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(async {
                let r = request_from(EXECUTE)?;
                let (mut agent, _, _path) = routed(&r)?;
                let response = agent.process(&r).await.map_err(|e| format!("{e:?}"))?;
                assert_eq!(
                    response.error.ok_or("missing refusal")?.code,
                    E::AdmUnknownOperation
                );

                enable(&mut agent, &r)?;
                agent.hello().await.map_err(|e| format!("{e:?}"))?;
                {
                    let calls = agent.transport.calls.lock().map_err(|_| "poisoned")?;
                    let (_, hello) = calls.last().ok_or("missing hello")?;
                    let operations = hello["operations"].as_array().ok_or("missing operations")?;
                    assert!(
                        operations
                            .iter()
                            .all(|entry| entry["operation"] != r.operation)
                    );
                }
                for (nonce, mut attempt, code) in
                    [(1, r.clone(), E::AdmInvalidParams), (2, r, E::AdmExpired)]
                {
                    attempt.nonce = URL_SAFE_NO_PAD.encode([nonce; 16]);
                    if code == E::AdmInvalidParams {
                        attempt.params["world_id"] = json!(attempt.target.world_id);
                    } else {
                        attempt.expires_at.clone_from(&attempt.issued_at);
                    }
                    resign(&mut attempt)?;
                    let response = agent
                        .process(&attempt)
                        .await
                        .map_err(|e| format!("{e:?}"))?;
                    assert_eq!(response.error.ok_or("missing refusal")?.code, code);
                }
                assert!(
                    agent
                        .store
                        .pending
                        .lock()
                        .map_err(|_| "poisoned")?
                        .is_empty()
                );
                Ok(())
            })
    })
}

#[test]
fn character_rescue_keeps_preview_commit_refusal_and_uncertainty_distinct() -> Result<(), WireError>
{
    on_connection_thread(|| {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(async {
                let preview = request_from(PREVIEW)?;
                let (mut agent, listener, _path) = routed(&preview)?;
                enable(&mut agent, &preview)?;
                let mut execute = request_from(EXECUTE)?;
                let durable = receipt(&execute)?;

                let (served, result) = tokio::join!(
                    reply(
                        &listener,
                        &preview,
                        NodeAdminReply::Completed {
                            receipt: Box::new(receipt(&preview)?)
                        }
                    ),
                    agent.process(&preview),
                );
                served?;
                let result = result.map_err(|e| format!("{e:?}"))?;
                assert_eq!(result.status, Status::Succeeded);
                assert!(result.result.is_none());
                assert!(result.dry_run_preview.is_some());

                for (nonce, outcome, refusal) in [
                    (
                        2,
                        NodeAdminReply::NotIssued {
                            code: E::AdmPreviewStale,
                        },
                        Some(E::AdmPreviewStale),
                    ),
                    (3, NodeAdminReply::ReadFailed, None),
                    (4, NodeAdminReply::IssuedUnknown, None),
                ] {
                    execute.nonce = URL_SAFE_NO_PAD.encode([nonce; 16]);
                    resign(&mut execute)?;
                    let (served, result) =
                        tokio::join!(reply(&listener, &execute, outcome), agent.process(&execute),);
                    served?;
                    if let Some(code) = refusal {
                        assert_eq!(
                            result
                                .map_err(|e| format!("{e:?}"))?
                                .error
                                .ok_or("missing refusal")?
                                .code,
                            code
                        );
                    } else {
                        assert!(matches!(result, Err(E::AdmTargetUnavailable)));
                    }
                }
                // Only the original receipt can close an issued-unknown attempt. No
                // second socket call is needed for result delivery or its exact replay.
                let binding = node_command_binding(&execute)?;
                agent
                    .store
                    .pending
                    .lock()
                    .map_err(|_| "poisoned")?
                    .remove(&preview.request_id);
                agent.store.node_receipt = Some((binding.clone(), durable.clone()));
                agent.reconcile().await.map_err(|e| format!("{e:?}"))?;
                {
                    let calls = agent.transport.calls.lock().map_err(|_| "poisoned")?;
                    let (_, wire) = calls.last().ok_or("missing recovered result")?;
                    assert_eq!(wire["status"], "succeeded");
                    assert_eq!(wire["game_ledger_id"], durable.ledger_id);
                    assert_eq!(
                        wire["result"]["relocation_receipt"],
                        execute.admin_operation_id
                    );
                    verify_signature(
                        wire,
                        wire["signature"].as_str().ok_or("missing signature")?,
                        &key().verifying_key(),
                    )?;
                }

                let original: Response = serde_json::from_value(
                    agent
                        .transport
                        .calls
                        .lock()
                        .map_err(|_| "poisoned")?
                        .last()
                        .ok_or("missing recovered result")?
                        .1
                        .clone(),
                )?;
                agent
                    .store
                    .results
                    .lock()
                    .map_err(|_| "poisoned results")?
                    .insert(execute.admin_operation_id.clone(), (binding, original));
                execute.reason.as_mut().ok_or("missing case")?.ticket_ref =
                    Some("support:other".into());
                execute.nonce = URL_SAFE_NO_PAD.encode([5; 16]);
                resign(&mut execute)?;
                let response = agent
                    .process(&execute)
                    .await
                    .map_err(|e| format!("{e:?}"))?;
                assert_eq!(
                    response.error.ok_or("missing conflict")?.code,
                    E::AdmIdempotencyConflict
                );
                Ok(())
            })
    })
}
