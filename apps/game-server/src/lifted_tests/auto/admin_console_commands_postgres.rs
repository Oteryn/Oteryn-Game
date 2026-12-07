use crate::{
    bestiary_postgres_harness::{
        CHANNEL, CHARACTER, Harness, SESSION, TestResult, WORLD, configured_admin, id, runtime,
    },
    node::{conformance_socket, secure_file::effective_uid},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use ed25519_dalek::SigningKey;
use oteryn_admin_agent::{
    channel::{Agent, SystemClock, Transport},
    config::{Config, NodeAdminConfig},
    policy::{OperationPolicy, Policy},
    store::{PostgresStore, signed_effect_ledger},
};
use oteryn_admin_contracts::{
    EffectLedgerReceipt, EffectLedgerStatus, ErrorCode, Operation, Request, Response,
    SignedEffectLedger, Target, digest, effect_command_digest, schemas, sign, signed_bytes,
    verify_signature,
};
use oteryn_gameplay_durability::admin_effects::EffectLedgerRead;
use serde_json::{Value, json};
use std::{
    os::unix::fs::DirBuilderExt,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::net::UnixListener;

const KICK: &str =
    include_str!("../../../../../docs/contracts/admin-control/v1/vectors/player.kick-v2.json");
const KICK_SCHEMA: &str = include_str!(
    "../../../../../docs/contracts/admin-control/v1/player.kick.v2.result.schema.json"
);
const MAINTENANCE: &str = include_str!(
    "../../../../../docs/contracts/admin-control/v1/vectors/phase-2/world.state.set-valid.json"
);
const MAINTENANCE_SCHEMA: &str = include_str!(
    "../../../../../docs/contracts/admin-control/v1/world.state.set.result.schema.json"
);

#[test]
fn postgres_console_signed_kick_v2_fences_only_current_generation_and_returns_receipt() -> TestResult
{
    postgres("adm_console_kick", kick)
}

#[test]
fn postgres_console_signed_maintenance_changes_world_admission_and_returns_receipt() -> TestResult {
    postgres("adm_console_maintenance", maintenance)
}

fn postgres(
    name: &'static str,
    case: impl AsyncFnOnce(&Harness) -> TestResult + Send + 'static,
) -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            runtime().map_err(|e| e.to_string())?.block_on(async {
                let harness = Harness::create(admin, name, false)
                    .await
                    .map_err(|e| e.to_string())?;
                let result = case(&harness).await.map_err(|e| e.to_string());
                harness.cleanup().await.map_err(|e| e.to_string())?;
                result
            })
        })?
        .join()
        .map_err(|_| "ADM console PostgreSQL test thread failed")??;
    Ok(())
}

async fn kick(h: &Harness) -> TestResult {
    let mut console = Console::new(h, Operation::PlayerKick).await?;
    let character = uuid(CHARACTER);
    let session = uuid(SESSION);
    sqlx::query("UPDATE game_durability_reconnect_sessions SET session_state=2 WHERE game_session_id=$1::text::uuid")
        .bind(&session).execute(&h.pool).await?;
    let params = |generation| {
        json!({
            "expected_game_session_id":session,
            "expected_session_generation":generation,
        })
    };
    let mut stale = console.request(KICK).await?;
    stale.target.character_id = Some(character.clone());
    stale.params = params("2");
    let mut target = serde_json::to_value(&stale.target)?;
    let node = uuid_text(h.node.fact().node_id().as_bytes());
    target["node_id"] = json!(node);
    target["channel_id"] = json!(uuid(CHANNEL));
    console.install_grant(&stale, 1, &target).await?;
    let rejected = console.deliver(stale).await?;
    assert_eq!(rejected["status"], "rejected");
    assert_eq!(rejected["error"]["code"], "ADM_PRECONDITION_FAILED");
    assert!(rejected["result"].is_null());
    assert!(!revoked(h, &session).await?);
    assert_eq!(h.count("admin_node_receipts").await?, 0);

    let mut preview = console.request(KICK).await?;
    preview.target.character_id = Some(character.clone());
    preview.params = params("1");
    preview.dry_run = true;
    let preview = console.deliver(preview).await?;
    assert_eq!(preview["status"], "succeeded");
    assert!(preview["result"].is_null());
    assert_eq!(preview["dry_run_preview"]["effects"][0]["id"], session);
    assert_eq!(
        preview["dry_run_preview"]["effects"][0]["before_revision"],
        "1"
    );
    check_preview(
        h,
        &preview,
        json!({
            "kind":"player_kick","node_id":node,"channel_id":uuid(CHANNEL),
            "session":{"game_session_id":session,"generation":"1"}
        }),
    )
    .await?;
    assert!(!revoked(h, &session).await?);
    probe_transport_replacement(h, None).await?;

    let mut command = console.request(KICK).await?;
    command.target.character_id = Some(character);
    command.params = params("1");
    command.params["preview_digest"] = preview["dry_run_preview"]["digest"].clone();
    let wire = console.deliver(command).await?;
    let result = check_receipt(
        h,
        &wire,
        Operation::PlayerKick,
        KICK_SCHEMA,
        "player.kick.v2",
    )
    .await?;
    assert_eq!(result, &json!({"fenced_session_generation":"1"}));
    assert!(revoked(h, &session).await?);
    assert_eq!(h.count("admin_node_receipts").await?, 2);
    probe_transport_replacement(h, Some(("P0001", "security revoked reconnect"))).await?;
    Ok(())
}

async fn revoked(h: &Harness, session: &str) -> TestResult<bool> {
    Ok(sqlx::query_scalar("SELECT security_revoked FROM game_durability_reconnect_sessions WHERE game_session_id=$1::text::uuid")
        .bind(session).fetch_one(&h.pool).await?)
}

async fn maintenance(h: &Harness) -> TestResult {
    let mut console = Console::new(h, Operation::WorldStateSet).await?;
    let mut preview = console.request(MAINTENANCE).await?;
    preview.dry_run = true;
    preview.params["expected_revision"] = json!("0");
    let target = serde_json::to_value(&preview.target)?;
    console.install_grant(&preview, 1, &target).await?;
    let preview = console.deliver(preview).await?;
    assert_eq!(preview["status"], "succeeded");
    assert!(preview["result"].is_null());
    assert_eq!(preview["dry_run_preview"]["effects"][0]["id"], uuid(WORLD));
    check_preview(
        h,
        &preview,
        json!({
            "kind":"world_state","world_id":uuid(WORLD),"previous_revision":null,
            "previous_state":"open","state":"maintenance","sessions":[]
        }),
    )
    .await?;
    assert_eq!(h.count("admin_world_admission").await?, 0);
    probe_transport_replacement(h, None).await?;

    console.install_authority(2, json!([])).await?;
    let mut denied = console.request(MAINTENANCE).await?;
    denied.params["expected_revision"] = json!("0");
    denied.params["preview_digest"] = preview["dry_run_preview"]["digest"].clone();
    let denial = console.deliver(denied.clone()).await?;
    let proof = console.ledger_proof(&denied).await?;
    assert_eq!(proof.evidence.status, EffectLedgerStatus::NoEffect);
    let Some(EffectLedgerReceipt::NoEffect(receipt)) = proof.evidence.receipt else {
        return Err("missing durable no-effect receipt".into());
    };
    assert_eq!(receipt.reason, ErrorCode::AdmForbidden);
    assert_eq!(denial["game_ledger_id"], receipt.ledger_id);
    assert_eq!(denial["status"], "rejected");
    assert_eq!(denial["error"]["code"], "ADM_FORBIDDEN");
    assert!(denial["result"].is_null());
    assert_eq!(h.count("admin_world_admission").await?, 0);
    assert_eq!(h.count("admin_node_receipts").await?, 1);
    assert_eq!(h.count("admin_effect_authorization_audit").await?, 1);

    let mut command = console.request(MAINTENANCE).await?;
    console.install_grant(&command, 3, &target).await?;
    command.params["expected_revision"] = json!("0");
    command.params["preview_digest"] = preview["dry_run_preview"]["digest"].clone();
    let wire = console.deliver(command.clone()).await?;
    let proof = console.ledger_proof(&command).await?;
    assert_eq!(proof.evidence.status, EffectLedgerStatus::Committed);
    let Some(EffectLedgerReceipt::Node(receipt)) = proof.evidence.receipt else {
        return Err("missing committed node receipt".into());
    };
    assert_eq!(wire["game_ledger_id"], receipt.ledger_id);
    let result = check_receipt(
        h,
        &wire,
        Operation::WorldStateSet,
        MAINTENANCE_SCHEMA,
        "world.state.set",
    )
    .await?;
    assert_eq!(
        result,
        &json!({"previous_state":"open","state":"maintenance","sessions_kicked":0})
    );
    let mut stale = console.request(MAINTENANCE).await?;
    stale.params["expected_revision"] = json!("0");
    stale.params["preview_digest"] = preview["dry_run_preview"]["digest"].clone();
    let refusal = console.deliver(stale.clone()).await?;
    assert_eq!(refusal["status"], "rejected");
    assert_eq!(refusal["error"]["code"], "ADM_PREVIEW_STALE");
    assert!(refusal["result"].is_null());
    let proof = console.ledger_proof(&stale).await?;
    assert_eq!(proof.evidence.status, EffectLedgerStatus::NoEffect);
    let Some(EffectLedgerReceipt::NoEffect(receipt)) = proof.evidence.receipt else {
        return Err("missing stale-preview no-effect receipt".into());
    };
    assert_eq!(receipt.reason, ErrorCode::AdmPreviewStale);
    assert_eq!(refusal["game_ledger_id"], receipt.ledger_id);
    assert_eq!(h.count("admin_node_receipts").await?, 2);

    let (state, revision): (String, String) = sqlx::query_as(
        "SELECT state,revision::text FROM admin_world_admission WHERE world_id=$1::text::uuid",
    )
    .bind(uuid(WORLD))
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(state, "maintenance");
    let checked_revision: i64 = sqlx::query_scalar(
        "SELECT authority_revision FROM admin_effect_authorization_audit WHERE operation_id=$1::text::uuid",
    )
    .bind(&revision)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(checked_revision, 3);
    assert_eq!(wire["effective_revision"], revision);
    assert_eq!(wire["admin_operation_id"], revision);
    assert!(!revoked(h, &uuid(SESSION)).await?);
    probe_transport_replacement(h, Some(("OTR03", "World login is closed"))).await?;
    Ok(())
}

async fn probe_transport_replacement(
    h: &Harness,
    expected_error: Option<(&str, &str)>,
) -> TestResult {
    let mut tx = h.pool.begin().await?;
    let outcome = sqlx::query(
        "UPDATE game_durability_reconnect_sessions
         SET session_state=2, current_generation=current_generation+1,
             current_transport_ref=decode(repeat('0b',16),'hex')
         WHERE game_session_id=$1::text::uuid",
    )
    .bind(uuid(SESSION))
    .execute(&mut *tx)
    .await;
    tx.rollback().await?;
    if let Some((code, message)) = expected_error {
        let error = outcome.err().ok_or("transport replacement was allowed")?;
        let error = error
            .as_database_error()
            .ok_or("expected a PostgreSQL refusal")?;
        assert_eq!(error.code().as_deref(), Some(code));
        assert_eq!(error.message(), message);
    } else {
        assert_eq!(outcome?.rows_affected(), 1);
    }
    Ok(())
}

async fn check_preview(h: &Harness, wire: &Value, impact: Value) -> TestResult {
    let preview_hash = wire["dry_run_preview"]["digest"]
        .as_str()
        .ok_or("missing preview digest")?;
    let artifact: Value = sqlx::query_scalar(
        "SELECT p.preview FROM admin_effect_previews p
         JOIN admin_effect_attempts a USING(request_id)
         JOIN admin_effect_authorization_audit audit USING(request_id)
         WHERE p.preview_digest=$1 AND p.request_id=$2::text::uuid
           AND a.state='committed' AND audit.authority_revision=1",
    )
    .bind(preview_hash)
    .bind(
        wire["request_id"]
            .as_str()
            .ok_or("missing preview request ID")?,
    )
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(artifact["contract"], "oteryn.admin-effect-preview.v1");
    assert_eq!(artifact["impact"], impact);
    assert_eq!(digest(&artifact).map_err(display)?, preview_hash);
    Ok(())
}

async fn check_receipt<'a>(
    h: &Harness,
    wire: &'a Value,
    op: Operation,
    pinned: &str,
    schema_name: &str,
) -> TestResult<&'a Value> {
    assert_eq!(wire["status"], "succeeded", "{wire}");
    assert!(wire["error"].is_null());
    assert!(wire["dry_run_preview"].is_null());
    assert_eq!(
        schemas()
            .map_err(display)?
            .get(&format!("{schema_name}.result.schema.json"))
            .map(String::as_str),
        Some(pinned)
    );
    op.validate_result(&wire["result"]).map_err(display)?;
    let (receipt, ledger_id): (Value, String) = sqlx::query_as(
        "SELECT r.receipt,l.ledger_id::text FROM admin_node_receipts r
         JOIN admin_command_ledger l USING (request_id)
         JOIN admin_effect_attempts a USING (request_id)
         JOIN admin_effect_authorization_audit audit USING (request_id)
         WHERE r.operation_id=$1::text::uuid AND l.status='succeeded'
           AND a.operation_id=r.operation_id AND a.state='committed' AND a.receipt=r.receipt
           AND audit.operation_id=r.operation_id",
    )
    .bind(
        wire["admin_operation_id"]
            .as_str()
            .ok_or("missing command ID")?,
    )
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(wire["game_ledger_id"], ledger_id);
    assert_eq!(wire["game_ledger_id"], receipt["ledger_id"]);
    assert_eq!(wire["completed_at"], receipt["completed_at"]);
    assert_eq!(wire["result"], receipt["result"]["result"]);
    Ok(&wire["result"])
}

#[derive(Clone, Default)]
struct Platform(Arc<Mutex<(Option<Value>, Option<Value>)>>);

impl Transport for Platform {
    async fn post(&self, endpoint: &str, body: Value) -> Result<Value, ErrorCode> {
        let mut state = self.0.lock().map_err(|_| ErrorCode::AdmInternal)?;
        match endpoint {
            "channel" => state.0.take().ok_or(ErrorCode::AdmAgentSuperseded),
            "results" if state.1.is_none() => {
                state.1 = Some(body);
                Ok(json!({"status":"recorded"}))
            }
            "hello" | "heartbeat" => Ok(Value::Null),
            _ => Err(ErrorCode::AdmInvalidParams),
        }
    }
}

struct Console<'a> {
    harness: &'a Harness,
    agent: Agent<Platform, PostgresStore, SystemClock>,
    _socket: SocketFile,
    listener: UnixListener,
}

impl<'a> Console<'a> {
    async fn new(h: &'a Harness, op: Operation) -> TestResult<Self> {
        let world = uuid(WORLD);
        let node = uuid_text(h.node.fact().node_id().as_bytes());
        let config = Config::parse(&format!(
            r#"
agent_id = "adm-console-conformance"
platform_endpoint = "https://platform.example/"
mtls_certificate_path = "cert.pem"
mtls_private_key_path = "key.pem"
mtls_ca_path = "ca.pem"
signing_key_path = "key"
policy_file_path = "policy"
db_url_env_name = "OTERYN_TEST_POSTGRES_ADMIN_URL"
owner_epoch = 1
worlds = ["{world}"]
nodes = ["{node}"]
build_revision = "conformance"
"#
        ))
        .map_err(display)?;
        let mut policy = Policy::parse(&format!(
            r#"
operations = {{}}

[[signers]]
key_id = "platform-admin-signer-1"
public_key = "{}"
not_before = "2026-01-01T00:00:00Z"
not_after = "2100-01-01T00:00:00Z"
"#,
            URL_SAFE_NO_PAD.encode(platform_key().verifying_key().to_bytes())
        ))
        .map_err(display)?;
        policy.operations.insert(
            op.name().into(),
            OperationPolicy {
                min_risk_class: op.minimum(),
                allowed_permissions: [op.permission().into()].into(),
                worlds: [world.clone()].into(),
            },
        );
        let mut agent = Agent {
            config,
            policy,
            transport: Platform::default(),
            read_pool: None,
            store: PostgresStore {
                pool: h.pool.clone(),
            },
            clock: SystemClock,
            signing_key: SigningKey::from_bytes(&[8; 32]),
        };
        let suffix: String = sqlx::query_scalar("SELECT uuidv7()::text")
            .fetch_one(&h.pool)
            .await?;
        let socket = SocketFile::new(&suffix)?;
        let listener = UnixListener::bind(&socket.0)?;
        agent.config.node_admin = Some(NodeAdminConfig {
            socket_path: socket.0.clone(),
            world_id: world,
            node_id: node,
            node_uid: effective_uid(),
        });
        let installed: bool = sqlx::query_scalar("SELECT game_admin_set_effect_owner($1,$2,$3)")
            .bind(format!("world/{}", uuid(WORLD)))
            .bind(&agent.config.agent_id)
            .bind(i64::try_from(agent.config.owner_epoch)?)
            .fetch_one(&h.pool)
            .await?;
        assert!(installed);
        Ok(Self {
            harness: h,
            agent,
            _socket: socket,
            listener,
        })
    }

    async fn install_authority(&self, revision: i64, grants: Value) -> TestResult {
        let installed: bool =
            sqlx::query_scalar("SELECT game_admin_replace_effect_authority('test',$1,$2)")
                .bind(revision)
                .bind(sqlx::types::Json(grants))
                .fetch_one(&self.harness.pool)
                .await?;
        assert!(installed);
        Ok(())
    }

    async fn install_grant(&self, request: &Request, revision: i64, target: &Value) -> TestResult {
        self.install_authority(
            revision,
            json!([{
                "admin_id":request.actor.admin_id,
                "operation":request.operation,
                "version":request.operation_version,
                "permission":request.actor.permission,
                "target":target
            }]),
        )
        .await
    }

    async fn request(&self, source: &str) -> TestResult<Request> {
        let vector: Value = serde_json::from_str(source)?;
        let pinned = &vector["request"];
        assert_eq!(
            signed_bytes(pinned).map_err(display)?,
            vector["canonical_signed_utf8"]
                .as_str()
                .ok_or("canonical ADM vector missing")?
                .as_bytes()
        );
        verify_signature(
            pinned,
            pinned["signature"]
                .as_str()
                .ok_or("fixture signature missing")?,
            &platform_key().verifying_key(),
        )
        .map_err(display)?;
        let mut envelope: Request = serde_json::from_value(pinned.clone())?;
        let (request_id, operation_id, nonce, issued_at, expires_at): (
            String,
            String,
            Vec<u8>,
            String,
            String,
        ) = sqlx::query_as(
            r#"SELECT uuidv7()::text, uuidv7()::text, uuid_send(uuidv7()),
            to_char(db_now AT TIME ZONE 'UTC','YYYY-MM-DD"T"HH24:MI:SS"Z"'),
            to_char((db_now + interval '1 minute') AT TIME ZONE 'UTC','YYYY-MM-DD"T"HH24:MI:SS"Z"')
            FROM (SELECT statement_timestamp() AS db_now) t"#,
        )
        .fetch_one(&self.harness.pool)
        .await?;
        envelope.request_id = request_id;
        envelope.admin_operation_id = operation_id;
        envelope.nonce = URL_SAFE_NO_PAD.encode(nonce);
        envelope.actor.mfa_at.clone_from(&issued_at);
        if envelope.actor.step_up_at.is_some() {
            envelope.actor.step_up_at = Some(issued_at.clone());
        }
        envelope.issued_at = issued_at;
        envelope.expires_at = expires_at;
        envelope.target = Target {
            world_id: Some(uuid(WORLD)),
            node_id: None,
            character_id: None,
            account_ref: None,
        };
        Ok(envelope)
    }

    async fn ledger_proof(&self, request: &Request) -> TestResult<SignedEffectLedger> {
        let epoch = self.agent.config.owner_epoch;
        let read = EffectLedgerRead {
            issuer: "platform/test",
            operation_id: &request.admin_operation_id,
            intent_digest: &effect_command_digest(request).map_err(display)?,
            previous_request_id: &request.request_id,
            agent_id: &self.agent.config.agent_id,
            owner_epoch: i64::try_from(epoch)?,
        };
        let proof = signed_effect_ledger(&self.harness.pool, &read, None, &self.agent.signing_key)
            .await
            .map_err(|code| format!("{code:?}"))?
            .ok_or("missing signed effect ledger evidence")?;
        proof
            .verify(&self.agent.signing_key.verifying_key())
            .map_err(display)?;
        let evidence = &proof.evidence;
        assert_eq!(evidence.issuer, read.issuer);
        assert_eq!(evidence.request_id, request.request_id);
        assert_eq!(evidence.admin_operation_id, request.admin_operation_id);
        assert_eq!(evidence.intent_digest, read.intent_digest);
        assert_eq!(evidence.original_agent_id, read.agent_id);
        assert_eq!(evidence.current_agent_id, read.agent_id);
        assert_eq!(evidence.original_owner_epoch, epoch);
        assert_eq!(evidence.current_owner_epoch, epoch);
        Ok(proof)
    }

    async fn deliver(&mut self, mut request: Request) -> TestResult<Value> {
        request.signature = sign(&request, &platform_key()).map_err(display)?;
        let platform = self.agent.transport.clone();
        platform.0.lock().map_err(|_| "Platform fixture lock")?.0 = Some(json!([&request]));
        let world = uuid(WORLD);
        let channel = uuid(CHANNEL);
        let (agent, socket) = tokio::time::timeout(Duration::from_secs(15), async {
            tokio::join!(
                self.agent.run(),
                conformance_socket::exchange(
                    &self.listener,
                    &self.harness.root,
                    &world,
                    &channel,
                    self.harness.node.fact()
                )
            )
        })
        .await?;
        assert_eq!(agent, Err(ErrorCode::AdmAgentSuperseded));
        socket?;
        let result = platform
            .0
            .lock()
            .map_err(|_| "Platform fixture lock")?
            .1
            .take()
            .ok_or("missing signed result")?;
        let _: Response = serde_json::from_value(result.clone())?;
        assert_eq!(result["request_id"], request.request_id);
        assert_eq!(result["admin_operation_id"], request.admin_operation_id);
        verify_signature(
            &result,
            result["signature"]
                .as_str()
                .ok_or("missing result signature")?,
            &self.agent.signing_key.verifying_key(),
        )
        .map_err(display)?;
        Ok(result)
    }
}

struct SocketFile(PathBuf);

impl SocketFile {
    fn new(suffix: &str) -> TestResult<Self> {
        let dir = std::env::temp_dir().join(format!("adm-{suffix}"));
        std::fs::DirBuilder::new().mode(0o700).create(&dir)?;
        Ok(Self(dir.join("node.sock")))
    }
}

impl Drop for SocketFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
        if let Some(dir) = self.0.parent() {
            let _ = std::fs::remove_dir(dir);
        }
    }
}

fn platform_key() -> SigningKey {
    SigningKey::from_bytes(&[7; 32])
}

fn uuid(seed: u8) -> String {
    uuid_text(&id(seed))
}

fn uuid_text(bytes: &[u8; 16]) -> String {
    sqlx::types::Uuid::from_bytes(*bytes).to_string()
}

fn display(error: impl std::fmt::Display) -> String {
    error.to_string()
}
