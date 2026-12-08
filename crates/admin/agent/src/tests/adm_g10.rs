use super::*;
use oteryn_admin_contracts::adm_g10::{NodeGmGrantResult, NodeStatsSetResult};
use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{UnixListener, UnixStream};

const GM: &[u8] = include_bytes!(
    "../../../../../docs/contracts/admin-control/v1/fixtures/adm-g10/player.gm.grant.vectors.json"
);
const STATS: &[u8] = include_bytes!(
    "../../../../../docs/contracts/admin-control/v1/fixtures/adm-g10/player.stats.set.vectors.json"
);

struct SocketPath(std::path::PathBuf);
impl Drop for SocketPath {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[tokio::test]
async fn gm_grant_routes_previews_execution_refusals_and_recovery() -> Result<(), WireError> {
    conformance(Operation::PlayerGmGrant, GM).await
}

#[tokio::test]
async fn stats_set_registers_signed_deliveries_only_for_the_offline_owner() -> Result<(), WireError>
{
    conformance(Operation::PlayerStatsSet, STATS).await
}

async fn conformance(op: Operation, bytes: &[u8]) -> Result<(), WireError> {
    let cases = parse_json(bytes)?["cases"].clone();
    let path =
        SocketPath(std::env::temp_dir().join(format!("adm-g10-{}.sock", uuid::Uuid::now_v7())));
    let listener = UnixListener::bind(&path.0)?;
    let (peer, _) = UnixStream::pair()?;
    let mut a = agent()?;
    let result_key = ed25519_dalek::SigningKey::from_bytes(&[8; 32]);
    let time = crate::policy::timestamp(
        cases["success"]["request"]["issued_at"]
            .as_str()
            .ok_or("missing issue time")?,
    )
    .ok_or("bad fixture time")?;
    enable_environment_trust(&mut a, "staging", &result_key, time - 3600, time + 3600)?;
    a.clock = FixedClock(time);
    a.policy.signers[0].key_id = cases["success"]["request"]["signer_key_id"]
        .as_str()
        .ok_or("missing signer")?
        .to_owned();
    let world = cases["success"]["request"]["target"]["world_id"]
        .as_str()
        .ok_or("missing world")?
        .to_owned();
    let node = uuid::Uuid::now_v7().to_string();
    a.config.worlds = vec![world.clone()];
    a.config.nodes = vec![node.clone()];
    a.config.node_admin = Some(crate::config::NodeAdminConfig {
        socket_path: path.0.clone(),
        world_id: world.clone(),
        node_id: node,
        node_uid: peer.peer_cred()?.uid(),
    });
    a.policy.operations.insert(
        op.name().into(),
        crate::policy::OperationPolicy {
            min_risk_class: op.minimum(),
            allowed_permissions: [op.permission().into()].into(),
            worlds: [world].into(),
        },
    );

    a.config.negotiate_wire_versions = true;
    a.transport.hello_reply = json!({
        "operations": [{"operation": op.name(), "version": 1}],
        "result_schema_revisions": [1],
    });
    a.hello().await.map_err(|code| format!("{code:?}"))?;

    if op == Operation::PlayerStatsSet {
        for label in ["preview", "success"] {
            let request = read_request(&cases, label)?;
            let response = a
                .process(&request)
                .await
                .map_err(|code| format!("{code:?}"))?;
            assert_eq!(
                response.error.map(|error| error.code),
                Some(E::AdmUnknownOperation)
            );
            let delivery = a
                .register_offline_character(request.clone())
                .await
                .map_err(|code| format!("{code:?}"))?;
            assert_eq!(delivery.request.signature, request.signature);
            let journal = a.store.pending.lock().map_err(|_| "poisoned journal")?;
            let retained = journal
                .get(&request.request_id)
                .ok_or("missing offline attempt")?;
            assert_eq!(retained.row.binding, node_command_binding(&request)?);
        }
        return Ok(());
    }

    for label in ["preview", "success", "forbidden", "stale_preview"] {
        let request = read_request(&cases, label)?;
        let expected: Response = serde_json::from_value(cases[label]["response"].clone())?;
        let receipt = if let Some(error) = expected.error.as_ref() {
            NodeAdminReply::NotIssued { code: error.code }
        } else {
            NodeAdminReply::Completed {
                receipt: Box::new(receipt(op, &cases, label, &expected)?),
            }
        };
        let process = async {
            a.process(&request)
                .await
                .map_err(|code| format!("{code:?}").into())
        };
        let test_peer = reply_once(&listener, &request, &receipt);
        let (actual, ()) = tokio::time::timeout(std::time::Duration::from_secs(3), async {
            tokio::try_join!(process, test_peer)
        })
        .await??;
        assert_eq!(actual.status, expected.status, "{label}");
        assert_eq!(
            actual.error.map(|error| error.code),
            expected.error.map(|error| error.code),
            "{label}"
        );
        assert_eq!(
            serde_json::to_value(actual.result)?,
            serde_json::to_value(expected.result)?
        );
        assert_eq!(
            serde_json::to_value(actual.dry_run_preview)?,
            serde_json::to_value(expected.dry_run_preview)?
        );
        assert_eq!(actual.effective_revision, expected.effective_revision);
        assert_eq!(actual.audit_event_ids, expected.audit_event_ids);
    }

    let success = read_request(&cases, "success")?;
    let expected: Response = serde_json::from_value(cases["success"]["response"].clone())?;
    let original_receipt = receipt(op, &cases, "success", &expected)?;
    a.store.node_receipt = Some((node_command_binding(&success)?, original_receipt));
    a.reconcile().await.map_err(|code| format!("{code:?}"))?;
    {
        let calls = a
            .transport
            .calls
            .lock()
            .map_err(|_| "poisoned test transport")?;
        let retained = calls
            .iter()
            .find_map(|(route, body)| {
                (route == "results" && body["request_id"] == success.request_id).then_some(body)
            })
            .ok_or("missing retained success publication")?;
        assert_eq!(retained["result"], serde_json::to_value(&expected.result)?);
        assert_eq!(
            retained["game_ledger_id"],
            serde_json::to_value(&expected.game_ledger_id)?
        );
    }

    a.store
        .results
        .lock()
        .map_err(|_| "poisoned results")?
        .insert(
            success.admin_operation_id.clone(),
            (node_command_binding(&success)?, expected),
        );
    for (label, code) in [
        ("invalid_params", E::AdmInvalidParams),
        ("conflicting_reuse", E::AdmIdempotencyConflict),
        ("expired_window", E::AdmExpired),
    ] {
        let request = read_request(&cases, label)?;
        if label == "expired_window" {
            a.clock =
                FixedClock(crate::policy::timestamp(&request.expires_at).ok_or("missing expiry")?);
        }
        let actual = a
            .process(&request)
            .await
            .map_err(|code| format!("{code:?}"))?;
        assert_eq!(actual.error.map(|error| error.code), Some(code), "{label}");
        assert!(actual.result.is_none());
    }
    Ok(())
}

fn read_request(cases: &Value, label: &str) -> Result<Request, WireError> {
    Ok(serde_json::from_value(cases[label]["request"].clone())?)
}

fn receipt(
    op: Operation,
    cases: &Value,
    label: &str,
    expected: &Response,
) -> Result<NodeReceipt, WireError> {
    let result = cases["success"]["response"]["result"].clone();
    let event_id = expected.audit_event_ids.first().cloned();
    let revision = cases["success"]["response"]["effective_revision"]
        .as_str()
        .ok_or("missing revision")?
        .to_owned();
    let result = match op {
        Operation::PlayerGmGrant => NodeResult::PlayerGmGrant(NodeGmGrantResult {
            value: serde_json::from_value(result)?,
            audit_event_id: event_id,
            effective_revision: revision,
        }),
        Operation::PlayerStatsSet => NodeResult::PlayerStatsSet(Box::new(NodeStatsSetResult {
            value: serde_json::from_value(result)?,
            audit_event_id: event_id,
            effective_revision: revision,
        })),
        _ => return Err("unexpected fixture operation".into()),
    };
    Ok(NodeReceipt {
        ledger_id: expected.game_ledger_id.clone().ok_or("missing ledger")?,
        request_id: read_request(cases, label)?.request_id,
        operation_id: expected.admin_operation_id.clone(),
        completed_at: expected
            .completed_at
            .clone()
            .ok_or("missing completion time")?,
        preview: expected.dry_run_preview.clone(),
        preview_revision: None,
        result,
    })
}

async fn reply_once(
    listener: &UnixListener,
    request: &Request,
    reply: &NodeAdminReply,
) -> Result<(), WireError> {
    let (mut stream, _) = listener.accept().await?;
    let size = stream.read_u32().await? as usize;
    assert!(size <= NODE_ADMIN_MAX_FRAME);
    let mut bytes = vec![0; size];
    stream.read_exact(&mut bytes).await?;
    let sent: NodeAdminRequest = serde_json::from_slice(&bytes)?;
    assert_eq!(sent.request.signature, request.signature);
    let bytes = serde_json::to_vec(reply)?;
    stream.write_u32(u32::try_from(bytes.len())?).await?;
    stream.write_all(&bytes).await?;
    Ok(())
}
