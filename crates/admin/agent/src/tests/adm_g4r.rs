use super::*;
use crate::config::NodeAdminConfig;
use serde_json::Value;
use std::path::{Path, PathBuf};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{UnixListener, UnixStream},
};

const WORLD: &str = "019a5620-0000-7000-8000-000000000001";

struct SocketPath(PathBuf);

impl Drop for SocketPath {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[test]
fn adm_g4r_agent_world_state_preserves_preview_receipt_and_refusals() -> Result<(), WireError> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(world_state())
        })?
        .join()
        .map_err(|_| "ADM World state socket test thread failed")?
}

async fn world_state() -> Result<(), WireError> {
    let mut agent = agent()?;
    agent.transport.reject_first_result = true;
    let path = SocketPath(std::env::temp_dir().join(format!("adm-{}.sock", uuid::Uuid::now_v7())));
    let listener = UnixListener::bind(&path.0)?;
    let (peer, _other) = UnixStream::pair()?;
    let node = uuid::Uuid::now_v7().to_string();
    let op = Operation::WorldStateSet;
    agent.config.worlds = vec![WORLD.into()];
    agent.config.nodes = vec![node.clone()];
    agent.config.node_admin = Some(NodeAdminConfig {
        socket_path: path.0.clone(),
        world_id: WORLD.into(),
        node_id: node.clone(),
        node_uid: peer.peer_cred()?.uid(),
    });
    agent.policy.operations.insert(
        op.name().into(),
        crate::policy::OperationPolicy {
            min_risk_class: op.minimum(),
            allowed_permissions: [op.permission().into()].into(),
            worlds: [WORLD.into()].into(),
        },
    );

    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../docs/contracts/admin-control/v1/fixtures/adm-g4r");
    let wire = parse_json(&std::fs::read(fixtures.join("world.state.set.json"))?)?;
    let cases = parse_json(&std::fs::read(
        fixtures.join("world.state.set.outcomes.json"),
    )?)?;
    let cases = cases
        .as_array()
        .ok_or("expected pinned World state cases")?;

    let mut base = request()?;
    base.kind = Kind::Command;
    base.operation = op.name().into();
    base.operation_version = serde_json::from_value(wire["operation_version"].clone())?;
    base.risk_class = op.minimum();
    base.actor.permission = op.permission().into();
    base.actor.step_up_at = Some(base.issued_at.clone());
    base.reason = Some(Reason {
        code: "TEST".into(),
        text: "World admission socket conformance".into(),
        ticket_ref: None,
    });
    base.target.world_id = Some(WORLD.into());
    base.target.node_id = Some(node);
    base.params = wire["params"].clone();

    let mut committed = None;
    for (index, case) in cases.iter().enumerate() {
        let mut attempt = base.clone();
        attempt.nonce = URL_SAFE_NO_PAD.encode([u8::try_from(index)? + 16; 16]);
        attempt.request_id = uuid::Uuid::now_v7().to_string();
        attempt.admin_operation_id = uuid::Uuid::now_v7().to_string();
        let reply: NodeAdminReply = serde_json::from_value(case["reply"].clone())?;
        if let NodeAdminReply::Completed { receipt } = &reply {
            attempt.request_id.clone_from(&receipt.request_id);
            attempt.admin_operation_id.clone_from(&receipt.operation_id);
            attempt.dry_run = receipt.preview.is_some();
        }
        resign(&mut attempt)?;

        let (served, response) = tokio::join!(
            serve(&listener, &attempt, &case["reply"]),
            agent.process(&attempt),
        );
        served?;

        match reply {
            NodeAdminReply::Completed { receipt } => {
                let response = response.map_err(|error| format!("{error:?}"))?;
                assert_eq!(response.status, Status::Succeeded);
                assert_eq!(response.request_id, receipt.request_id);
                assert_eq!(response.admin_operation_id, receipt.operation_id);
                assert_eq!(response.game_ledger_id.as_ref(), Some(&receipt.ledger_id));
                assert_eq!(response.completed_at.as_ref(), Some(&receipt.completed_at));
                let wire_response = serde_json::to_value(&response)?;
                if attempt.dry_run {
                    assert_eq!(wire_response["result"], Value::Null);
                    assert_eq!(
                        wire_response["dry_run_preview"],
                        case["reply"]["receipt"]["preview"]
                    );
                    assert_eq!(response.effective_revision.as_deref(), Some("0"));
                } else {
                    assert_eq!(wire_response["result"], wire["result"]);
                    assert_eq!(
                        response.effective_revision.as_ref(),
                        Some(&receipt.operation_id)
                    );
                    committed = Some(receipt);
                    assert!(response.dry_run_preview.is_none());
                }
                verify_signature(&response, &response.signature, &key().verifying_key())?;
            }
            NodeAdminReply::NotIssued { code } => {
                let response = response.map_err(|error| format!("{error:?}"))?;
                assert_eq!(
                    response.status,
                    if code == E::AdmExpired {
                        Status::Expired
                    } else {
                        Status::Rejected
                    }
                );
                let detail = response.error.as_ref().ok_or("expected refusal")?;
                assert_eq!(detail.code, code);
                assert_eq!(code.retryable(), detail.retryable);
                assert!(response.result.is_none());
            }
            NodeAdminReply::ReadFailed | NodeAdminReply::IssuedUnknown => {
                assert!(matches!(response, Err(E::AdmTargetUnavailable)));
                assert!(
                    agent
                        .store
                        .pending
                        .lock()
                        .map_err(|_| "poisoned")?
                        .contains_key(&attempt.request_id)
                );
                if matches!(reply, NodeAdminReply::IssuedUnknown) {
                    let mut recovered = committed.take().ok_or("missing committed example")?;
                    recovered.request_id.clone_from(&attempt.request_id);
                    recovered
                        .operation_id
                        .clone_from(&attempt.admin_operation_id);
                    agent.store.node_receipt = Some((node_command_binding(&attempt)?, *recovered));

                    // Platform has already delivered the command once. Recover its
                    // receipt and resend only the signed result after a lost ack.
                    for _ in 0..2 {
                        agent
                            .store
                            .pending
                            .lock()
                            .map_err(|_| "poisoned")?
                            .get_mut(&attempt.request_id)
                            .ok_or("missing delivery")?
                            .retry_at = tokio::time::Instant::now();
                        agent
                            .reconcile()
                            .await
                            .map_err(|error| format!("{error:?}"))?;
                    }
                    let calls = agent.transport.calls.lock().map_err(|_| "poisoned")?;
                    let [(first_endpoint, first), (second_endpoint, second)] = calls.as_slice()
                    else {
                        return Err("expected two result delivery attempts".into());
                    };
                    assert_eq!(first_endpoint, "results");
                    assert_eq!(second_endpoint, "results");
                    assert_eq!(first, second);
                    assert_eq!(first["request_id"], attempt.request_id);
                    assert_eq!(first["admin_operation_id"], attempt.admin_operation_id);
                    assert_eq!(first["result"], wire["result"]);
                    let recorded: Response = serde_json::from_value(first.clone())?;
                    verify_signature(&recorded, &recorded.signature, &key().verifying_key())?;
                    assert!(
                        !agent
                            .store
                            .pending
                            .lock()
                            .map_err(|_| "poisoned")?
                            .contains_key(&attempt.request_id)
                    );
                }
            }
            NodeAdminReply::KickPreview { .. } => return Err("unexpected kick preview".into()),
            NodeAdminReply::MarketCancelPreview { .. } => {
                return Err("unexpected market reply".into());
            }
            NodeAdminReply::CharacterDisconnectPending
            | NodeAdminReply::CharacterDisconnectPreview { .. } => {
                return Err("unexpected character disconnect reply".into());
            }
        }
    }

    let mut invalid = base.clone();
    invalid.params["unexpected"] = json!(true);
    resign(&mut invalid)?;
    let invalid = agent
        .process(&invalid)
        .await
        .map_err(|error| format!("{error:?}"))?;
    assert_eq!(invalid.error.map(|e| e.code), Some(E::AdmInvalidParams));

    base.expires_at.clone_from(&base.issued_at);
    base.issued_at = "2026-11-05T11:59:59Z".into();
    base.actor.step_up_at = Some(base.issued_at.clone());
    resign(&mut base)?;
    let expired = agent
        .process(&base)
        .await
        .map_err(|error| format!("{error:?}"))?;
    assert_eq!(expired.status, Status::Expired);
    assert_eq!(expired.error.map(|e| e.code), Some(E::AdmExpired));
    Ok(())
}

async fn serve(
    listener: &UnixListener,
    expected: &Request,
    reply: &Value,
) -> Result<(), WireError> {
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        let (mut stream, _) = listener.accept().await?;
        let length = stream.read_u32().await? as usize;
        assert!(length <= NODE_ADMIN_MAX_FRAME);
        let mut bytes = vec![0; length];
        stream.read_exact(&mut bytes).await?;
        let received: NodeAdminRequest = serde_json::from_value(parse_json(&bytes)?)?;
        assert_eq!(
            serde_json::to_value(received.request)?,
            serde_json::to_value(expected)?
        );
        let bytes = serde_json::to_vec(reply)?;
        stream.write_u32(u32::try_from(bytes.len())?).await?;
        stream.write_all(&bytes).await?;
        Ok(())
    })
    .await?
}

#[tokio::test]
async fn node_messages_are_offered_only_with_environment_trust_and_a_policy_rule()
-> Result<(), WireError> {
    let ops = [Operation::PlayerMessage, Operation::WorldBroadcast];
    for (trusted, allowed) in [(true, false), (false, true), (true, true)] {
        let mut agent = agent()?;
        agent.config.worlds = vec![WORLD.into()];
        agent.config.node_admin = Some(NodeAdminConfig {
            socket_path: "/run/oteryn/admin.sock".into(),
            world_id: WORLD.into(),
            node_id: uuid::Uuid::now_v7().to_string(),
            node_uid: 1,
        });
        if trusted {
            agent.signing_key = ed25519_dalek::SigningKey::from_bytes(&[13; 32]);
            agent.policy.environment = Some(crate::policy::Environment::Test);
            agent.config.environment_trust = Some(crate::config::EnvironmentTrust {
                environment: crate::policy::Environment::Test,
                public_key: agent.signing_key.verifying_key(),
                not_before: NOW - 1,
                not_after: NOW + 1,
            });
        }
        if allowed {
            for op in ops {
                agent.policy.operations.insert(
                    op.name().into(),
                    crate::policy::OperationPolicy {
                        min_risk_class: op.minimum(),
                        allowed_permissions: [op.permission().into()].into(),
                        worlds: [WORLD.into()].into(),
                    },
                );
            }
        }
        agent.hello().await.map_err(|error| format!("{error:?}"))?;
        let calls = agent.transport.calls.lock().map_err(|_| "poisoned")?;
        let (_, hello) = calls.last().ok_or("missing hello")?;
        for op in ops {
            let offered = hello["operations"]
                .as_array()
                .ok_or("invalid hello")?
                .iter()
                .any(|item| item["operation"] == op.name());
            assert_eq!(offered, trusted && allowed, "{}", op.name());
        }
    }
    Ok(())
}
