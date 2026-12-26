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
    store::PostgresStore,
};
use oteryn_admin_contracts::{
    ErrorCode, Operation, Request, Response, Target, schemas, sign, signed_bytes, verify_signature,
};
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
const DRAIN: &str = include_str!(
    "../../../../../docs/contracts/admin-control/v1/vectors/phase-2/node.drain-valid.json"
);
const DRAIN_SCHEMA: &str =
    include_str!("../../../../../docs/contracts/admin-control/v1/node.drain.result.schema.json");

#[test]
fn postgres_console_signed_drain_closes_admission_and_ends_no_session() -> TestResult {
    postgres("adm_console_drain", drain)
}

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
    assert!(preview["game_ledger_id"].is_null());
    assert_eq!(h.count("admin_node_receipts").await?, 0);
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
    assert_eq!(h.count("admin_node_receipts").await?, 1);
    probe_transport_replacement(h, Some(("P0001", "security revoked reconnect"))).await?;
    Ok(())
}

#[test]
fn postgres_kick_preview_recovers_after_losing_the_socket_reply() -> TestResult {
    postgres("adm_kick_preview_recovery", kick_preview_recovery)
}

async fn kick_preview_recovery(h: &Harness) -> TestResult {
    let mut console = Console::new(h, Operation::PlayerKick).await?;
    let session = uuid(SESSION);
    sqlx::query("UPDATE game_durability_reconnect_sessions SET session_state=2 WHERE game_session_id=$1::uuid")
        .bind(&session).execute(&h.pool).await?;
    let mut request = console.request(KICK).await?;
    request.target.character_id = Some(uuid(CHARACTER));
    request.params = json!({
        "expected_game_session_id": session,
        "expected_session_generation": "1"
    });
    request.dry_run = true;
    request.signature = sign(&request, &platform_key()).map_err(display)?;
    let world = uuid(WORLD);
    let channel = uuid(CHANNEL);
    let (_, projection) = tokio::time::timeout(Duration::from_secs(10), async {
        tokio::join!(console.agent.process(&request), async {
            let (stream, reply) = conformance_socket::projected_reply(
                &console.listener,
                &h.root,
                &world,
                &channel,
                h.node.fact(),
            )
            .await?;
            drop(stream);
            Ok::<_, std::io::Error>(reply)
        })
    })
    .await?;
    let oteryn_admin_contracts::NodeAdminReply::KickPreview { preview, .. } = projection? else {
        return Err("node did not project the kick".into());
    };
    drop(console);

    let body: Option<Value> = sqlx::query_scalar(
        "UPDATE admin_result_delivery SET retry_at=clock_timestamp()
         WHERE request_id=$1::uuid RETURNING body",
    )
    .bind(&request.request_id)
    .fetch_one(&h.pool)
    .await?;
    assert!(body.is_none());
    let mut restarted = Console::new(h, Operation::PlayerKick).await?;
    restarted.agent.config.node_admin = None;
    restarted.agent.transport.1 = Some(Arc::new(tokio::sync::Notify::new()));
    let result = tokio::time::timeout(Duration::from_secs(10), restarted.agent.run()).await?;
    assert_eq!(result, Err(ErrorCode::AdmAgentSuperseded));
    let posted = restarted
        .agent
        .transport
        .0
        .lock()
        .map_err(|_| "Platform fixture lock")?
        .1
        .take()
        .ok_or("restart did not POST the original kick preview")?;
    assert_eq!(posted["request_id"], request.request_id);
    assert_eq!(posted["admin_operation_id"], request.admin_operation_id);
    assert_eq!(posted["status"], "succeeded");
    assert_eq!(posted["effective_revision"], "1");
    let completed_at: String = sqlx::query_scalar(
        "SELECT rollback_preview->>'completed_at' FROM admin_result_delivery WHERE request_id=$1::uuid",
    )
    .bind(&request.request_id)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(posted["completed_at"], completed_at);
    assert_eq!(posted["dry_run_preview"], serde_json::to_value(preview)?);
    assert!(posted["result"].is_null());
    assert!(posted["game_ledger_id"].is_null());
    verify_signature(
        &posted,
        posted["signature"].as_str().ok_or("missing signature")?,
        &restarted.agent.signing_key.verifying_key(),
    )
    .map_err(display)?;
    assert_eq!(h.count("admin_node_receipts").await?, 0);
    assert_eq!(h.count("admin_command_claims").await?, 0);
    assert!(!revoked(h, &session).await?);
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
    let preview = console.deliver(preview).await?;
    assert_eq!(preview["status"], "succeeded");
    assert!(preview["result"].is_null());
    assert_eq!(preview["dry_run_preview"]["effects"][0]["id"], uuid(WORLD));
    assert_eq!(h.count("admin_world_admission").await?, 0);
    probe_transport_replacement(h, None).await?;

    let mut command = console.request(MAINTENANCE).await?;
    command.params["expected_revision"] = json!("0");
    command.params["preview_digest"] = preview["dry_run_preview"]["digest"].clone();
    let wire = console.deliver(command.clone()).await?;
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
    assert_eq!(refusal["error"]["code"], "ADM_PRECONDITION_FAILED");
    assert!(refusal["result"].is_null());
    assert_eq!(h.count("admin_node_receipts").await?, 2);

    let (state, revision): (String, String) = sqlx::query_as(
        "SELECT state,revision::text FROM admin_world_admission WHERE world_id=$1::text::uuid",
    )
    .bind(uuid(WORLD))
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(state, "maintenance");
    assert_eq!(h.count("admin_effect_authorization_audit").await?, 0);
    assert_eq!(h.count("admin_effect_attempts").await?, 0);
    assert_eq!(wire["effective_revision"], revision);
    assert_eq!(wire["admin_operation_id"], revision);
    assert!(!revoked(h, &uuid(SESSION)).await?);
    probe_transport_replacement(h, Some(("OTR03", "World login is closed"))).await?;
    Ok(())
}

async fn drain(h: &Harness) -> TestResult {
    let mut console = Console::new(h, Operation::NodeDrain).await?;
    let node = uuid_text(h.node.fact().node_id().as_bytes());
    let admission = async || -> TestResult<Option<(String, String)>> {
        Ok(sqlx::query_as(
            "SELECT state,revision::text FROM admin_world_admission WHERE world_id=$1::text::uuid",
        )
        .bind(uuid(WORLD))
        .fetch_optional(&h.pool)
        .await?)
    };

    let mut preview = console.request(DRAIN).await?;
    preview.target.node_id = Some(node.clone());
    preview.dry_run = true;
    let preview = console.deliver(preview).await?;
    assert_eq!(preview["status"], "succeeded", "{preview}");
    assert!(preview["result"].is_null());
    assert_eq!(preview["effective_revision"], "0");
    assert_eq!(preview["dry_run_preview"]["effects"][0]["id"], uuid(WORLD));
    assert_eq!(admission().await?, None);
    probe_transport_replacement(h, None).await?;

    let mut command = console.request(DRAIN).await?;
    command.target.node_id = Some(node.clone());
    command.params["preview_digest"] = preview["dry_run_preview"]["digest"].clone();
    let wire = console.deliver(command).await?;
    let result = check_receipt(h, &wire, Operation::NodeDrain, DRAIN_SCHEMA, "node.drain").await?;
    assert_eq!(
        result,
        &json!({"admission_closed":true,"gameplay_sealed":false,"sessions_remaining":1})
    );
    let closed = admission().await?;
    assert_eq!(
        closed,
        Some((
            "closed".to_owned(),
            wire["admin_operation_id"]
                .as_str()
                .ok_or("missing command ID")?
                .to_owned()
        ))
    );
    assert!(!revoked(h, &uuid(SESSION)).await?);
    probe_transport_replacement(h, Some(("OTR03", "World login is closed"))).await?;

    // The preview saw the open World.
    let mut stale = console.request(DRAIN).await?;
    stale.target.node_id = Some(node.clone());
    stale.params["preview_digest"] = preview["dry_run_preview"]["digest"].clone();
    let refusal = console.deliver(stale).await?;
    assert_eq!(refusal["error"]["code"], "ADM_PREVIEW_STALE");

    let mut repeated = console.request(DRAIN).await?;
    repeated.target.node_id = Some(node);
    let wire = console.deliver(repeated).await?;
    assert_eq!(wire["result"]["sessions_remaining"], 1);
    assert_eq!(admission().await?, closed);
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
         WHERE r.operation_id=$1::text::uuid AND l.status='succeeded'",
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
struct Platform(
    Arc<Mutex<(Option<Value>, Option<Value>)>>,
    Option<Arc<tokio::sync::Notify>>,
);

impl Transport for Platform {
    async fn post(&self, endpoint: &str, body: Value) -> Result<Value, ErrorCode> {
        if endpoint == "channel" {
            let batch = self.0.lock().map_err(|_| ErrorCode::AdmInternal)?.0.take();
            if batch.is_none()
                && let Some(notify) = &self.1
            {
                notify.notified().await;
            }
            return batch.ok_or(ErrorCode::AdmAgentSuperseded);
        }
        let mut state = self.0.lock().map_err(|_| ErrorCode::AdmInternal)?;
        match endpoint {
            "results" if state.1.is_none() => {
                state.1 = Some(body);
                if let Some(notify) = &self.1 {
                    notify.notify_one();
                }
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
        let mut agent = Agent::new(
            config,
            policy,
            Platform::default(),
            None,
            PostgresStore {
                pool: h.pool.clone(),
            },
            SystemClock,
            SigningKey::from_bytes(&[8; 32]),
        );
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
        Ok(Self {
            harness: h,
            agent,
            _socket: socket,
            listener,
        })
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
