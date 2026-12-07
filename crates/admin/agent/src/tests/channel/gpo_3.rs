use super::*;

const OPERATION: &str = "character.session.disconnect";
const PERMISSION: &str = "game.player.session.disconnect";
const WORLD: &str = "2a020304-0506-7008-800a-0b0c0d0e0f2a";
const CHANNEL: &str = "2b020304-0506-7008-800a-0b0c0d0e0f2b";

#[tokio::test]
async fn disconnect_is_opt_in_and_validates_the_signed_request_before_dispatch()
-> Result<(), WireError> {
    let mut agent = agent()?;
    agent.config.worlds = vec![WORLD.into()];
    agent.config.node_admin = Some(crate::config::NodeAdminConfig {
        socket_path: std::env::temp_dir().join(uuid::Uuid::now_v7().to_string()),
        world_id: WORLD.into(),
        node_id: uuid::Uuid::now_v7().to_string(),
        node_uid: 1,
    });
    let mut r = request()?;
    r.operation = OPERATION.into();
    r.kind = Kind::Command;
    r.risk_class = RiskClass::R3;
    r.actor.permission = PERMISSION.into();
    r.actor.step_up_at = Some(r.issued_at.clone());
    r.reason = Some(Reason {
        code: "INCIDENT".into(),
        text: "Disconnect the affected character".into(),
        ticket_ref: Some("CASE-31".into()),
    });
    r.target.world_id = Some(WORLD.into());
    r.target.character_id = Some("29020304-0506-7008-800a-0b0c0d0e0f29".into());
    r.target.account_ref = Some("07020304-0506-7008-800a-0b0c0d0e0f07".into());
    r.params = json!({
        "channel_id": CHANNEL,
        "active_session_id": "32020304-0506-7008-800a-0b0c0d0e0f32",
        "session_generation": "1",
        "expected_session_revision": "1"
    });
    r.dry_run = true;
    resign(&mut r)?;
    let refused = agent.process(&r).await.map_err(|e| format!("{e:?}"))?;
    assert_eq!(refused.error.map(|e| e.code), Some(E::AdmUnknownOperation));

    agent.policy.operations.insert(
        OPERATION.into(),
        crate::policy::OperationPolicy {
            min_risk_class: RiskClass::R3,
            allowed_permissions: [PERMISSION.into()].into(),
            worlds: [WORLD.into()].into(),
        },
    );
    let mut bad = r.clone();
    bad.params["unexpected"] = json!(true);
    bad.nonce = URL_SAFE_NO_PAD.encode([2; 16]);
    resign(&mut bad)?;
    let refused = agent.process(&bad).await.map_err(|e| format!("{e:?}"))?;
    assert_eq!(refused.error.map(|e| e.code), Some(E::AdmInvalidParams));

    let mut expired = r.clone();
    expired.expires_at = expired.issued_at.clone();
    expired.nonce = URL_SAFE_NO_PAD.encode([3; 16]);
    resign(&mut expired)?;
    let refused = agent
        .process(&expired)
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(refused.status, Status::Expired);
    assert_eq!(refused.error.map(|e| e.code), Some(E::AdmExpired));

    let refused = agent.process(&r).await.map_err(|e| format!("{e:?}"))?;
    assert_eq!(refused.error.map(|e| e.code), Some(E::AdmTargetUnavailable));
    Ok(())
}

const FIXTURE_REQUEST: &str = include_str!(
    "../../../../../../docs/contracts/admin-control/v1/fixtures/gpo-3/execute.request.json"
);
const FIXTURE_ENDED: &str = include_str!(
    "../../../../../../docs/contracts/admin-control/v1/fixtures/gpo-3/ended.result.json"
);

#[test]
fn disconnect_delivers_only_the_recovered_terminal_receipt_after_pending() -> Result<(), WireError>
{
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async {
                    tokio::time::timeout(
                        std::time::Duration::from_secs(5),
                        pending_disconnect_delivery(),
                    )
                    .await?
                })
        })?
        .join()
        .map_err(|_| "disconnect channel case panicked")?
}

async fn pending_disconnect_delivery() -> Result<(), WireError> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let request: Request = serde_json::from_str(FIXTURE_REQUEST)?;
    let terminal: Response = serde_json::from_str(FIXTURE_ENDED)?;
    let agent_key = ed25519_dalek::SigningKey::from_bytes(&[8; 32]);
    verify_signature(&request, &request.signature, &key().verifying_key())?;
    verify_signature(&terminal, &terminal.signature, &agent_key.verifying_key())?;

    struct SocketPath(std::path::PathBuf);
    impl Drop for SocketPath {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    let path =
        SocketPath(std::env::temp_dir().join(format!("gpo-3-{}.sock", uuid::Uuid::now_v7())));
    let listener = tokio::net::UnixListener::bind(&path.0)?;
    let (peer, _other) = tokio::net::UnixStream::pair()?;
    let mut agent = agent()?;
    agent.signing_key = agent_key;
    agent.config.worlds = vec![WORLD.into()];
    agent.config.node_admin = Some(crate::config::NodeAdminConfig {
        socket_path: path.0.clone(),
        world_id: WORLD.into(),
        node_id: uuid::Uuid::now_v7().to_string(),
        node_uid: peer.peer_cred()?.uid(),
    });
    agent.policy.operations.insert(
        OPERATION.into(),
        crate::policy::OperationPolicy {
            min_risk_class: RiskClass::R3,
            allowed_permissions: [PERMISSION.into()].into(),
            worlds: [WORLD.into()].into(),
        },
    );

    let serve = async {
        let (mut stream, _) = listener.accept().await?;
        let length = stream.read_u32().await?;
        let mut bytes = vec![0; usize::try_from(length)?];
        stream.read_exact(&mut bytes).await?;
        let sent: NodeAdminRequest = serde_json::from_slice(&bytes)?;
        assert_eq!(sent.request.admin_operation_id, request.admin_operation_id);
        let pending = serde_json::to_vec(&NodeAdminReply::CharacterDisconnectPending)?;
        stream.write_u32(u32::try_from(pending.len())?).await?;
        stream.write_all(&pending).await?;
        Ok::<_, WireError>(())
    };
    let deliver = async {
        agent
            .deliver(json!([&request]))
            .await
            .map_err(|err| -> WireError { format!("{err:?}").into() })
    };
    tokio::try_join!(serve, deliver)?;
    assert!(
        agent
            .transport
            .calls
            .lock()
            .map_err(|_| "poisoned")?
            .is_empty()
    );
    assert_eq!(agent.store.pending.lock().map_err(|_| "poisoned")?.len(), 1);
    assert_eq!(agent.store.rejected_audits, 0);

    let Some(OperationResult::CharacterSessionDisconnect(result)) = terminal.result else {
        return Err("fixture terminal body has the wrong operation shape".into());
    };
    agent.store.node_receipt = Some((
        node_command_binding(&request)?,
        NodeReceipt {
            request_id: terminal.request_id,
            operation_id: terminal.admin_operation_id,
            ledger_id: terminal.game_ledger_id.ok_or("fixture ledger ID")?,
            completed_at: terminal.completed_at.ok_or("fixture completion time")?,
            preview: None,
            preview_revision: None,
            result: NodeResult::CharacterSessionDisconnect(result),
        },
    ));
    agent.reconcile().await.map_err(|err| format!("{err:?}"))?;
    let calls = agent.transport.calls.lock().map_err(|_| "poisoned")?;
    let [(endpoint, body)] = calls.as_slice() else {
        return Err("expected one terminal delivery".into());
    };
    assert_eq!(endpoint, "results");
    assert_eq!(
        *body,
        serde_json::from_str::<serde_json::Value>(FIXTURE_ENDED)?
    );
    assert!(
        agent
            .store
            .pending
            .lock()
            .map_err(|_| "poisoned")?
            .is_empty()
    );
    Ok(())
}
