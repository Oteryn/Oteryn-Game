use super::*;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use ed25519_dalek::SigningKey;
use native_admission_source::{
    character_commands::{Decision, Input},
    character_services_v2::CharacterCommandIntentV2,
};
use oteryn_admin_agent::{
    channel::{Agent, Clock, Transport},
    config::Config,
    policy::Policy,
    store::PostgresStore,
};
use oteryn_admin_contracts::{ErrorCode, Request, Status, canonical, sign};
use serde_json::{Value, json};

const OPERATION: &str = "character.deletion.status.get";
const PERMISSION: &str = "game.player.deletion.status.read";

#[derive(Clone)]
struct ChannelFixture;
impl Clock for ChannelFixture {
    fn now(&self) -> i64 {
        1793880000
    }
}

impl Transport for ChannelFixture {
    async fn post(&self, _: &str, _: Value) -> Result<Value, ErrorCode> {
        Ok(Value::Null)
    }
}

#[test]
fn deletion_status_reads_committed_schedule_and_tombstone_and_atomically_audits_replay()
-> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    std::thread::Builder::new()
        .name("admin-character-deletion".into())
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            let run = || -> TestResult {
                tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()?
                    .block_on(async move {
                        let database = Database::create(admin, "admin_deletion").await?;
                        let result = deletion_status_cases(&database).await;
                        let cleanup = database.cleanup().await;
                        result?;
                        cleanup
                    })
            };
            run().map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "character deletion status thread panicked")?
        .map_err(Into::into)
}

async fn deletion_status_cases(database: &Database) -> TestResult {
    let root = DurabilityRoot::connect_test_runtime(&database.url)?;
    assert!(root.maintain_ready_once().await?);
    let pool = sqlx::PgPool::connect(&database.url).await?;
    let retained = fence_parent().join(&database.name);
    std::fs::create_dir(&retained)?;
    let recovery = CharacterRecoveryStore::open(&retained, "character-primary", "game-ops")
        .map_err(|error| format!("{error:?}"))?;
    let fresh = recovery
        .authorize_fresh_store(id(11), 100)
        .map_err(|e| format!("{e:?}"))?;
    root.admit_fresh_character_recovery(&fresh)
        .await
        .map_err(|e| format!("{e:?}"))?;
    drop(fresh);
    let fence = recovery.seal_current().map_err(|e| format!("{e:?}"))?;
    let authority = root
        .open_character_authority(&fence)
        .await
        .map_err(|e| format!("{e:?}"))?;
    let node = register(&root, 1, None).await?;
    initialize_s2(&root, &node).await?;
    assign_world(&pool, &root, &node, 90, 95).await?;
    configure(&pool, ["profile-1", "ruleset-1", "content-1", "starter-1"]).await?;
    allow(&root, &node, 31).await?;
    let created = root
        .bootstrap_character(&authority, &node, &intent(21, 31, 1)?)
        .await
        .map_err(|e| format!("{e:?}"))?;
    let character = uuid(*created.character_id.as_bytes());
    let account = uuid(id(31));
    let world = uuid(id(90));
    sqlx::query("INSERT INTO game_character_progression_state SELECT character_id,1,50,1000,profile_revision,ruleset_revision,content_revision,'simulation-1','evidence-1','declaration-1','policy-1','reward-1' FROM game_character_roots WHERE character_id=$1::uuid")
        .bind(&character).execute(&pool).await?;
    let now: i64 = sqlx::query_scalar("SELECT game_account_closure_now()")
        .fetch_one(&pool)
        .await?;
    sqlx::query("CREATE TABLE deletion_test_clock(value bigint NOT NULL)")
        .execute(&pool)
        .await?;
    sqlx::query("INSERT INTO deletion_test_clock VALUES($1)")
        .bind(now)
        .execute(&pool)
        .await?;
    // The next service decision rejects a projection revision ahead of its clock.
    // Drive both clocks from the fixture so committed revisions stay readable.
    sqlx::raw_sql(
        "GRANT SELECT ON deletion_test_clock TO oteryn_game_runtime;
        CREATE OR REPLACE FUNCTION game_character_service_now() RETURNS bigint LANGUAGE sql STABLE
        SET search_path=pg_catalog,public AS 'SELECT value FROM deletion_test_clock';
        CREATE OR REPLACE FUNCTION game_character_service_projection_now() RETURNS bigint LANGUAGE sql VOLATILE
        SET search_path=pg_catalog,public AS 'SELECT value FROM deletion_test_clock';",
    )
    .execute(&pool)
    .await?;

    let mutate = |fixture: &'static str, number: u8, revision: u64, cancel: Option<u8>| {
        let account = &account;
        let character = &character;
        let root = &root;
        let authority = &authority;
        let node = &node;
        async move {
            let mut raw: Value = serde_json::from_str(fixture)?;
            let operation = uuid(id(number));
            raw["operation_id"] = json!(operation);
            raw["issuer_decision_id"] = json!(uuid(id(number + 40)));
            raw["source_revision"] = json!(number.to_string());
            raw["character_id"] = json!(character);
            raw["account_id"] = json!(account);
            raw["expected_character_revision"] = json!(revision.to_string());
            raw["issued_at_source"] = json!(now.to_string());
            raw["expires_at_source"] = json!((now + 300).to_string());
            if let Some(schedule) = cancel {
                raw["deletion_operation_id"] = json!(uuid(id(schedule)));
            }
            let command = raw["command"].as_str().ok_or("fixture command missing")?;
            let fields = [
                "contract_version",
                "command",
                "variant",
                "issuer_authority",
                "issuer_decision_id",
                "source_revision",
                "operation_id",
                "character_id",
                "account_id",
                "expected_character_revision",
                "deletion_operation_id",
                "issued_at_source",
                "expires_at_source",
                "audience",
            ]
            .into_iter()
            .filter_map(|key| raw.get(key).map(|value| (key.into(), value.clone())))
            .collect();
            let raw = CharacterCommandIntentV2::from_fields(fields)
                .and_then(|intent| intent.encode())
                .map_err(|error| format!("{error:?}"))?;
            root.await_ready().await?;
            let result = root
                .decide_character_service(
                    authority,
                    node,
                    "oteryn:character-authority:primary",
                    (command, &operation, u64::from(number)),
                    Input::Intent(&raw),
                )
                .await;
            assert!(
                matches!(&result, Decision::Publish { result_code, .. } if result_code == "CHAR_CMD_OK"),
                "{command} ({operation}): {result:?}"
            );
            Ok::<_, Box<dyn std::error::Error>>(())
        }
    };
    let schedule =
        include_str!("../../../../../docs/contracts/fixtures/character-services-v2/schedule.json");
    let cancel =
        include_str!("../../../../../docs/contracts/fixtures/character-services-v2/cancel.json");

    let read_pool = sqlx::postgres::PgPoolOptions::new()
        .after_connect(|conn, _| {
            Box::pin(async {
                sqlx::query("SET ROLE oteryn_game_admin_read")
                    .execute(conn)
                    .await?;
                Ok(())
            })
        })
        .connect(&database.url)
        .await?;
    let write_pool = sqlx::postgres::PgPoolOptions::new()
        .after_connect(|conn, _| {
            Box::pin(async {
                sqlx::query("SET ROLE oteryn_game_admin_agent")
                    .execute(conn)
                    .await?;
                Ok(())
            })
        })
        .connect(&database.url)
        .await?;
    let key = SigningKey::from_bytes(&[7; 32]);
    let policy = Policy::parse(&format!(
        r#"
[[signers]]
key_id = "platform-admin-signer-1"
public_key = "{}"
not_before = "2026-01-01T00:00:00Z"
not_after = "2027-01-01T00:00:00Z"
[operations."{OPERATION}"]
min_risk_class = "R1"
allowed_permissions = ["{PERMISSION}"]
worlds = ["{world}"]
"#,
        URL_SAFE_NO_PAD.encode(key.verifying_key().to_bytes())
    ))
    .map_err(|e| e.to_string())?;
    let config = Config::parse(&format!(
        r#"
agent_id="deletion-test-agent"
platform_endpoint="https://platform.example/"
mtls_certificate_path="cert.pem"
mtls_private_key_path="key.pem"
mtls_ca_path="ca.pem"
signing_key_path="signing.key"
policy_file_path="policy.toml"
db_url_env_name="ADMIN_TEST_DB_URL"
owner_epoch=1
worlds=["{world}"]
nodes=[]
build_revision="test-build"
"#
    ))
    .map_err(|e| e.to_string())?;
    let mut agent = Agent::new(
        config,
        policy,
        ChannelFixture,
        Some(read_pool),
        PostgresStore { pool: write_pool },
        ChannelFixture,
        key,
    );
    let request = |number: u8, schedule: u8| -> TestResult<Request> {
        let mut r: Request = serde_json::from_str(include_str!(
            "../../../../../docs/contracts/admin-control/v1/fixtures/gpo-6/request.json"
        ))?;
        r.request_id = uuid(id(number));
        r.admin_operation_id = r.request_id.clone();
        r.nonce = URL_SAFE_NO_PAD.encode([number; 16]);
        r.target.account_ref = Some(account.clone());
        r.target.character_id = Some(character.clone());
        r.target.world_id = Some(world.clone());
        r.params["schedule_operation_id"] = json!(uuid(id(schedule)));
        r.signature = sign(&r, &agent_key()).map_err(|e| e.to_string())?;
        Ok(r)
    };

    mutate(schedule, 35, 1, None).await?;
    let r = request(55, 35)?;
    let first = agent.process(&r).await.map_err(|e| format!("{e:?}"))?;
    assert_eq!(first.status, Status::Succeeded, "{first:?}");
    let pending = serde_json::to_value(&first)?;
    assert_eq!(pending["result"]["lifecycle"], "DELETION_PENDING");
    assert_eq!(pending["result"]["character_revision"], "2");

    // A cancellation changes live status but leaves the original audit immutable.
    mutate(cancel, 36, 2, Some(35)).await?;
    let mut replay = r.clone();
    replay.nonce = URL_SAFE_NO_PAD.encode([56; 16]);
    replay.signature = sign(&replay, &agent_key()).map_err(|e| e.to_string())?;
    let exact = agent.process(&replay).await.map_err(|e| format!("{e:?}"))?;
    assert_eq!(
        canonical(&first).map_err(|e| e.to_string())?,
        canonical(&exact).map_err(|e| e.to_string())?
    );

    replay.nonce = URL_SAFE_NO_PAD.encode([57; 16]);
    replay.params["case_ref"] = json!("case-18");
    replay.signature = sign(&replay, &agent_key()).map_err(|e| e.to_string())?;
    let conflict = agent.process(&replay).await.map_err(|e| format!("{e:?}"))?;
    assert_eq!(
        conflict.error.ok_or("conflict missing")?.code,
        ErrorCode::AdmIdempotencyConflict
    );

    for (request_id, schedule_id, error) in [
        (58, 35, ErrorCode::DeletionScheduleSuperseded),
        (59, 70, ErrorCode::DeletionStatusUnavailable),
        (60, 35, ErrorCode::ScopeDenied),
    ] {
        let mut r = request(request_id, schedule_id)?;
        if error == ErrorCode::ScopeDenied {
            r.target.account_ref = Some(uuid(id(32)));
            r.signature = sign(&r, &agent_key()).map_err(|e| e.to_string())?;
        }
        let refusal = agent.process(&r).await.map_err(|e| format!("{e:?}"))?;
        assert_eq!(refusal.error.ok_or("refusal missing")?.code, error);
    }

    mutate(schedule, 37, 3, None).await?;
    let deadline: i64 = sqlx::query_scalar(
        "SELECT effective_at FROM game_character_service_deletions WHERE character_id=$1::uuid",
    )
    .bind(&character)
    .fetch_one(&pool)
    .await?;
    sqlx::query("UPDATE deletion_test_clock SET value=$1")
        .bind(deadline)
        .execute(&pool)
        .await?;
    let still_pending = agent
        .process(&request(61, 37)?)
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(
        serde_json::to_value(still_pending)?["result"]["lifecycle"],
        "DELETION_PENDING"
    );
    let finalization_time = deadline
        + native_admission_source::character_services_v2::MAX_INTENT_TTL_SECONDS as i64;
    sqlx::query("UPDATE deletion_test_clock SET value=$1")
        .bind(finalization_time)
        .execute(&pool)
        .await?;
    let page = root.finalize_character_service_deletion_page(&authority, &node, None, &Default::default()).await?;
    assert_eq!(page.finalized, 1);
    assert_eq!(page.failed, 0);
    let terminal_request = request(62, 37)?;
    let terminal = agent
        .process(&terminal_request)
        .await
        .map_err(|e| format!("{e:?}"))?;
    let body = serde_json::to_value(&terminal)?;
    assert_eq!(body["result"]["lifecycle"], "DELETED");
    assert_eq!(body["result"]["tombstone_ref"], uuid(id(37)));
    assert_eq!(body["result"]["finalized_at"], finalization_time.to_string());

    let retained: Value = sqlx::query_scalar(
        "SELECT i.result FROM admin_idempotency i JOIN admin_command_ledger l
         ON l.ledger_id=(i.result->>'game_ledger_id')::uuid AND
            l.admin_operation_id=i.admin_operation_id
         WHERE l.admin_operation_id=$1::uuid AND l.status='succeeded' AND
           convert_from(l.canonical_request,'UTF8')::jsonb->'params'->>'case_ref'='case-17'",
    )
    .bind(&terminal_request.admin_operation_id)
    .fetch_one(&pool)
    .await?;
    assert_eq!(retained, body);
    let audit_count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM admin_command_ledger
         WHERE admin_operation_id=$1::uuid AND status='succeeded'",
    )
    .bind(&r.admin_operation_id)
    .fetch_one(&pool)
    .await?;
    assert_eq!(
        audit_count, 1,
        "the exact replay must keep a single successful audit"
    );
    // Change one subject fact at the ledger boundary, after the channel read.
    // The receipt insert and audit share a transaction, so both must roll back.
    sqlx::raw_sql("CREATE FUNCTION deletion_test_scope_change() RETURNS trigger LANGUAGE plpgsql AS
        'BEGIN NEW.target := NEW.target || jsonb_build_object(''account_ref'', null); RETURN NEW; END';
        CREATE TRIGGER aa_deletion_test_scope_change BEFORE INSERT ON admin_command_ledger
        FOR EACH ROW WHEN (NEW.status = 'succeeded') EXECUTE FUNCTION deletion_test_scope_change();")
        .execute(&pool).await?;
    let r = request(63, 37)?;
    let rejected = agent.process(&r).await.map_err(|e| format!("{e:?}"))?;
    assert_eq!(
        rejected.error.ok_or("commit scope refusal missing")?.code,
        ErrorCode::AdmInternal
    );
    let retained: bool = sqlx::query_scalar(
        "SELECT EXISTS (
        SELECT 1 FROM admin_idempotency WHERE admin_operation_id=$1::uuid
    ) OR EXISTS (
        SELECT 1 FROM admin_command_ledger WHERE admin_operation_id=$1::uuid AND status='succeeded'
    )",
    )
    .bind(&r.admin_operation_id)
    .fetch_one(&pool)
    .await?;
    assert!(
        !retained,
        "scope loss must roll back the successful read receipt"
    );
    eprintln!("deletion status read and receipt assertions reached PostgreSQL");

    std::fs::remove_dir_all(fence_parent().join(&database.name))?;
    Ok(())
}

fn agent_key() -> SigningKey {
    SigningKey::from_bytes(&[7; 32])
}
