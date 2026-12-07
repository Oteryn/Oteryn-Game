use super::*;
use crate::channel::http_fixture::receive_batch;
use ed25519_dalek::{Signer, SigningKey};
use serde_json::Value;

mod envelope_properties;

type TestAgent = Agent<FakeTransport, MemoryStore, FixedClock>;

fn last_result(agent: &TestAgent) -> Result<Value, WireError> {
    let (endpoint, body) = agent
        .transport
        .calls
        .lock()
        .map_err(|_| "poisoned transport")?
        .pop()
        .ok_or("no result posted")?;
    assert_eq!(endpoint, "results");
    Ok(body)
}

fn assert_no_commit(agent: &TestAgent, label: &str) -> Result<(), WireError> {
    assert!(
        !agent
            .store
            .commit_attempted
            .load(std::sync::atomic::Ordering::SeqCst),
        "{label}: commit called"
    );
    assert!(
        agent
            .store
            .pending
            .lock()
            .map_err(|_| "poisoned journal")?
            .is_empty(),
        "{label}: effect journaled"
    );
    Ok(())
}

async fn rejected(
    agent: &mut TestAgent,
    request: &Request,
    code: E,
    label: &str,
) -> Result<Value, WireError> {
    let retained = serde_json::to_value(&agent.store.results)?;
    let audits = agent.store.rejected_audits;
    let body = json!([request]);
    assert_eq!(agent.deliver(body).await, Ok(()), "{label}");
    let result = last_result(agent)?;
    assert_eq!(result["error"]["code"], json!(code), "{label}");
    assert_eq!(
        result["error"]["retryable"],
        json!(code.retryable()),
        "{label}"
    );
    assert_eq!(
        result["status"],
        json!(if code == E::AdmExpired {
            Status::Expired
        } else {
            Status::Rejected
        }),
        "{label}"
    );
    assert_eq!(result["request_id"], request.request_id, "{label}");
    assert_eq!(
        result["admin_operation_id"], request.admin_operation_id,
        "{label}"
    );
    assert_eq!(result.get("result"), Some(&Value::Null), "{label}");
    assert_eq!(result.get("dry_run_preview"), Some(&Value::Null), "{label}");
    assert_eq!(result["audit_event_ids"], json!([]), "{label}");
    let signature = result["signature"].as_str().ok_or("unsigned refusal")?;
    verify_signature(&result, signature, &agent.signing_key.verifying_key())?;
    // The base records a refusal audit. No effect transaction or replay result may be written.
    assert_eq!(agent.store.rejected_audits, audits + 1, "{label}");
    assert_eq!(
        serde_json::to_value(&agent.store.results)?,
        retained,
        "{label}"
    );
    assert_no_commit(agent, label)?;
    Ok(result)
}

fn assert_no_store_activity(agent: &TestAgent, label: &str) -> Result<(), WireError> {
    assert_no_commit(agent, label)?;
    assert!(
        agent
            .store
            .results
            .lock()
            .map_err(|_| "poisoned results")?
            .is_empty(),
        "{label}: retained result"
    );
    assert!(agent.store.nonces.is_empty(), "{label}: claimed nonce");
    assert_eq!(agent.store.rejected_audits, 0, "{label}: refusal audit");
    assert!(
        agent
            .transport
            .calls
            .lock()
            .map_err(|_| "poisoned transport")?
            .is_empty(),
        "{label}: response posted"
    );
    Ok(())
}

#[tokio::test]
async fn rejects_tampered_unsigned_untrusted_and_retired_signers() -> Result<(), WireError> {
    let base = request()?;
    let foreign = SigningKey::from_bytes(&[29; 32]);
    let mut agent = agent()?;

    let mut unsigned = serde_json::to_value(&base)?;
    unsigned
        .as_object_mut()
        .ok_or("request must be an object")?
        .remove("signature");
    assert_eq!(
        agent.deliver(json!([unsigned])).await,
        Err(E::AdmInvalidParams)
    );
    assert_no_store_activity(&agent, "absent signature")?;

    let mut tampered = base.clone();
    tampered.actor.admin_id.push_str("-changed");
    rejected(&mut agent, &tampered, E::AdmBadSignature, "tampered field").await?;

    let mut empty = base.clone();
    empty.signature.clear();
    rejected(&mut agent, &empty, E::AdmBadSignature, "empty signature").await?;

    let mut unknown_key = base.clone();
    unknown_key.signer_key_id.push_str("-unknown");
    resign(&mut unknown_key)?;
    rejected(
        &mut agent,
        &unknown_key,
        E::AdmSignerUntrusted,
        "wrong key id",
    )
    .await?;

    let mut foreign_envelope = base.clone();
    foreign_envelope.signature = sign(&foreign_envelope, &foreign)?;
    rejected(
        &mut agent,
        &foreign_envelope,
        E::AdmBadSignature,
        "foreign key with local id",
    )
    .await?;
    foreign_envelope.signer_key_id = "platform-admin-signer-staging".into();
    foreign_envelope.signature = sign(&foreign_envelope, &foreign)?;
    rejected(
        &mut agent,
        &foreign_envelope,
        E::AdmSignerUntrusted,
        "foreign signer id",
    )
    .await?;

    let current = agent.policy.clone();
    agent.policy.signers[0]
        .not_after
        .clone_from(&base.issued_at);
    rejected(
        &mut agent,
        &base,
        E::AdmSignerUntrusted,
        "expired signer key",
    )
    .await?;

    let retired = agent.policy.signers[0].key_id.clone();
    agent.policy = current;
    agent.policy.signers[0].key_id = "platform-admin-signer-2".into();
    agent.policy.signers[0].public_key = URL_SAFE_NO_PAD.encode(foreign.verifying_key().to_bytes());
    assert_eq!(base.signer_key_id, retired);
    rejected(
        &mut agent,
        &base,
        E::AdmSignerUntrusted,
        "rotated-out signer",
    )
    .await?;

    let mut rotated = base;
    rotated
        .signer_key_id
        .clone_from(&agent.policy.signers[0].key_id);
    rotated.signature = sign(&rotated, &foreign)?;
    assert_eq!(agent.deliver(json!([rotated])).await, Ok(()));
    assert_eq!(last_result(&agent)?["status"], json!(Status::Succeeded));
    assert_eq!(
        agent
            .store
            .results
            .lock()
            .map_err(|_| "poisoned results")?
            .len(),
        1
    );
    Ok(())
}

#[tokio::test]
async fn rejects_expired_future_and_overlong_validity_windows() -> Result<(), WireError> {
    let mut agent = agent()?;
    for (label, issued, expires) in [
        ("expires at now", "11:59:30", "12:00:00"),
        ("issued beyond clock skew", "12:00:31", "12:01:00"),
        ("expiry beyond query lifetime", "12:00:00", "12:01:01"),
        ("expires before issue", "12:00:20", "12:00:19"),
    ] {
        let mut request = request()?;
        request.issued_at = format!("2026-11-05T{issued}Z");
        request.expires_at = format!("2026-11-05T{expires}Z");
        resign(&mut request)?;
        rejected(&mut agent, &request, E::AdmExpired, label).await?;
    }
    assert!(agent.store.nonces.is_empty());
    Ok(())
}

#[tokio::test]
async fn rejects_unknown_envelopes_and_closed_params_overrides() -> Result<(), WireError> {
    let mut agent = agent()?;
    let base = request()?;
    let mut unknown = base.clone();
    unknown.operation = "unknown.operation".into();
    resign(&mut unknown)?;
    rejected(
        &mut agent,
        &unknown,
        E::AdmUnknownOperation,
        "operation name",
    )
    .await?;
    let mut version = base.clone();
    version.operation_version += 1;
    resign(&mut version)?;
    rejected(
        &mut agent,
        &version,
        E::AdmUnknownOperation,
        "operation version",
    )
    .await?;
    let mut contract = base.clone();
    contract.contract = "oteryn.admin-control.v2".into();
    resign(&mut contract)?;
    rejected(
        &mut agent,
        &contract,
        E::AdmUnknownOperation,
        "contract version",
    )
    .await?;
    assert!(agent.store.nonces.is_empty());

    for (nonce, (field, value)) in [
        ("target", json!(base.target)),
        ("world_id", json!("w-antica")),
        ("actor", json!(base.actor)),
        ("admin_operation_id", json!(base.admin_operation_id)),
        ("signature", json!(base.signature)),
    ]
    .into_iter()
    .enumerate()
    {
        let mut request = base.clone();
        request.nonce = URL_SAFE_NO_PAD.encode((nonce as u128).to_be_bytes());
        request.params[field] = value;
        resign(&mut request)?;
        rejected(&mut agent, &request, E::AdmInvalidParams, field).await?;
    }
    Ok(())
}

fn alert_ack(risk: RiskClass) -> Result<(TestAgent, Request), WireError> {
    let mut agent = agent()?;
    let mut request = alert_ack_request(&mut agent)?;
    agent
        .policy
        .operations
        .get_mut(&request.operation)
        .ok_or("missing alert policy")?
        .min_risk_class = risk;
    request.risk_class = risk;
    request.actor.step_up_at = Some(request.issued_at.clone());
    resign(&mut request)?;
    Ok((agent, request))
}

#[tokio::test]
async fn rejects_out_of_scope_downgraded_and_stale_controls() -> Result<(), WireError> {
    let (mut agent, base) = alert_ack(RiskClass::R3)?;
    agent.config.worlds.push("w-secura".into());
    let mut outside = base.clone();
    outside.target.world_id = Some("w-secura".into());
    resign(&mut outside)?;
    rejected(
        &mut agent,
        &outside,
        E::AdmForbidden,
        "world outside the operation allowlist",
    )
    .await?;

    agent.config.worlds.retain(|world| world != "w-secura");
    agent
        .policy
        .operations
        .get_mut(&outside.operation)
        .ok_or("missing alert policy")?
        .worlds
        .insert("w-secura".into());
    outside.nonce = URL_SAFE_NO_PAD.encode([4; 16]);
    resign(&mut outside)?;
    rejected(
        &mut agent,
        &outside,
        E::AdmTargetNotFound,
        "permitted world outside agent ownership",
    )
    .await?;

    let mut downgrade = base.clone();
    downgrade.nonce = URL_SAFE_NO_PAD.encode([2; 16]);
    downgrade.risk_class = RiskClass::R2;
    resign(&mut downgrade)?;
    rejected(
        &mut agent,
        &downgrade,
        E::AdmRiskClassMismatch,
        "R3 claimed as R2",
    )
    .await?;

    let mut stale_step_up = base;
    stale_step_up.nonce = URL_SAFE_NO_PAD.encode([3; 16]);
    stale_step_up.actor.step_up_at = Some("2026-11-05T11:54:59Z".into());
    resign(&mut stale_step_up)?;
    rejected(
        &mut agent,
        &stale_step_up,
        E::AdmControlMissing,
        "step-up older than five minutes",
    )
    .await?;
    Ok(())
}

#[tokio::test]
async fn rejects_missing_stale_and_self_r4_approvals_and_mismatched_preview()
-> Result<(), WireError> {
    // Raising an advertised command's minimum exercises R4 without an R4 executor.
    let (mut agent, base) = alert_ack(RiskClass::R4)?;
    rejected(&mut agent, &base, E::AdmControlMissing, "missing approval").await?;

    for (nonce, admin_id, approved_at, code, label) in [
        (
            2,
            "a-3",
            "2026-11-05T11:30:00Z",
            E::AdmControlMissing,
            "approval at age limit",
        ),
        (
            3,
            base.actor.admin_id.as_str(),
            base.issued_at.as_str(),
            E::AdmControlMissing,
            "self-approval",
        ),
        (
            4,
            "a-3",
            base.issued_at.as_str(),
            E::AdmPreviewStale,
            "unbound preview",
        ),
    ] {
        let mut request = base.clone();
        request.nonce = URL_SAFE_NO_PAD.encode([nonce; 16]);
        request.approvals.push(Approval {
            admin_id: admin_id.into(),
            approved_at: approved_at.into(),
            approval_id: uuid::Uuid::now_v7().to_string(),
        });
        request.params["preview_digest"] = json!(digest(&base.params)?);
        resign(&mut request)?;
        rejected(&mut agent, &request, code, label).await?;
    }
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn rejects_nonce_replay_and_operation_id_conflict_without_a_second_commit()
-> Result<(), WireError> {
    let (mut agent, first) = alert_ack(RiskClass::R2)?;
    agent.store.delay_ack_reply = true;
    assert_eq!(agent.deliver(json!([first])).await, Ok(()));
    let committed = last_result(&agent)?;
    assert_eq!(committed["status"], json!(Status::Succeeded));
    assert!(
        agent
            .store
            .commit_attempted
            .load(std::sync::atomic::Ordering::SeqCst)
    );
    assert_eq!(
        agent
            .store
            .results
            .lock()
            .map_err(|_| "poisoned results")?
            .len(),
        1
    );
    agent
        .store
        .commit_attempted
        .store(false, std::sync::atomic::Ordering::SeqCst);
    rejected(&mut agent, &first, E::AdmReplay, "captured envelope").await?;

    let mut older_nonce = first.clone();
    older_nonce.nonce = URL_SAFE_NO_PAD.encode([2; 16]);
    // Claim as if it was seen 23:59:59 ago. The signed request itself is fresh.
    assert_eq!(
        agent
            .store
            .claim_nonce(&older_nonce.nonce, NOW - 86_399)
            .await,
        Ok(true)
    );
    resign(&mut older_nonce)?;
    rejected(
        &mut agent,
        &older_nonce,
        E::AdmReplay,
        "nonce just inside retention",
    )
    .await?;

    let audits = agent.store.rejected_audits;
    let mut retry = first;
    retry.request_id = uuid::Uuid::now_v7().to_string();
    retry.nonce = URL_SAFE_NO_PAD.encode([3; 16]);
    resign(&mut retry)?;
    assert_eq!(agent.deliver(json!([retry])).await, Ok(()));
    assert_eq!(
        last_result(&agent)?,
        committed,
        "identical intent returns the retained result"
    );
    assert_no_commit(&agent, "identical intent")?;
    assert_eq!(agent.store.rejected_audits, audits);

    retry.request_id = uuid::Uuid::now_v7().to_string();
    retry.nonce = URL_SAFE_NO_PAD.encode([4; 16]);
    retry.params["alert_id"] = json!(uuid::Uuid::now_v7().to_string());
    resign(&mut retry)?;
    rejected(
        &mut agent,
        &retry,
        E::AdmIdempotencyConflict,
        "changed intent",
    )
    .await?;
    Ok(())
}

#[tokio::test]
async fn refusal_result_signature_requires_the_agents_result_key() -> Result<(), WireError> {
    let mut agent = agent()?;
    agent.signing_key = SigningKey::from_bytes(&[44; 32]);
    let mut request = request()?;
    request.signature.clear();
    let result = rejected(&mut agent, &request, E::AdmBadSignature, "invalid request").await?;
    let signature = result["signature"].as_str().ok_or("unsigned refusal")?;
    // Platform verifies this signature with the enrolled result key before opening its transaction.
    assert!(verify_signature(&result, signature, &key().verifying_key()).is_err());
    Ok(())
}

#[test]
fn refuses_oversize_duplicate_and_deep_channel_bodies_before_store_access() -> Result<(), WireError>
{
    async fn deliver_wire(agent: &mut TestAgent, bytes: &[u8]) -> Result<Result<(), E>, WireError> {
        Ok(match receive_batch(bytes).await? {
            Ok(batch) => agent.deliver(batch).await,
            Err(code) => Err(code),
        })
    }

    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async {
                    let mut agent = agent()?;
                    let at_limit = format!("[]{}", " ".repeat(1_048_574));
                    assert_eq!(deliver_wire(&mut agent, at_limit.as_bytes()).await?, Ok(()));
                    assert_no_store_activity(&agent, "HTTP body at limit")?;
                    let over_limit = at_limit + " ";
                    let batch = serde_json::to_string(&json!([request()?]))?;
                    let nested = batch.replace(
                        "\"params\":{}",
                        &format!(
                            "\"params\":{{\"deep\":{}null{}}}",
                            "[".repeat(256),
                            "]".repeat(256)
                        ),
                    );
                    let duplicate =
                        batch.replace("\"params\":{}", r#""params":{"target":null,"target":null}"#);
                    let many_requests = serde_json::to_string(&json!(vec![request()?; 33]))?;
                    for (label, body, code) in [
                        ("HTTP body limit", over_limit, E::AdmLimitExceeded),
                        ("I-JSON depth", nested, E::AdmInvalidParams),
                        ("duplicate JSON name", duplicate, E::AdmInvalidParams),
                        ("batch limit", many_requests, E::AdmLimitExceeded),
                    ] {
                        assert_eq!(
                            deliver_wire(&mut agent, body.as_bytes()).await?,
                            Err(code),
                            "{label}"
                        );
                        assert_no_store_activity(&agent, label)?;
                    }
                    Ok(())
                })
        })?
        .join()
        .map_err(|_| "HTTP body test panicked")?
}

#[tokio::test]
async fn jcs_refuses_a_signature_over_non_canonical_bytes() -> Result<(), WireError> {
    let mut agent = agent()?;
    let mut request = request()?;
    let mut unsigned = serde_json::to_value(&request)?;
    unsigned
        .as_object_mut()
        .ok_or("request must be an object")?
        .remove("signature");
    let noncanonical = serde_json::to_vec_pretty(&unsigned)?;
    assert_ne!(noncanonical, signed_bytes(&request)?);
    request.signature = URL_SAFE_NO_PAD.encode(key().sign(&noncanonical).to_bytes());
    rejected(
        &mut agent,
        &request,
        E::AdmBadSignature,
        "signature over pretty JSON",
    )
    .await?;

    // Transport framing may contain whitespace when the signature covers JCS.
    resign(&mut request)?;
    let pretty = serde_json::to_vec_pretty(&json!([request]))?;
    let body = parse_json(&pretty)?;
    assert_eq!(agent.deliver(body).await, Ok(()));
    assert_eq!(last_result(&agent)?["status"], json!(Status::Succeeded));
    Ok(())
}
