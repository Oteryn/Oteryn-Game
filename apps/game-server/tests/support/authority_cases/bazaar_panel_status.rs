use super::TestResult;
use super::item_transfer_postgres_cases as native;
use oteryn_admin_agent::{
    channel::{Agent, Clock, Transport},
    config::Config,
    policy::Policy,
    store::PostgresStore,
};
use oteryn_admin_contracts::{ErrorCode, Request, Status, sign, verify_signature};
use serde_json::{Value, json};
use sqlx::{PgPool, postgres::PgPoolOptions};

const FIXTURE: &str = include_str!(
    "../../../../../docs/contracts/admin-control/v1/fixtures/gpo-14-a/custody-status.json"
);

#[test]
fn bazaar_custody_status_audits_funded_saga_and_retains_signed_replay() -> TestResult {
    let Some(admin) = native::configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            native::runtime()
                .and_then(|runtime| {
                    runtime.block_on(async {
                        let h = native::Harness::create(admin, "bazaar_panel").await?;
                        let result = async {
                            super::bazaar_gold::run_gold(&h).await?;
                            status_cases(&h.pool).await
                        }
                        .await;
                        h.cleanup().await?;
                        result
                    })
                })
                .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "Bazaar panel PostgreSQL worker failed")??;
    Ok(())
}

#[derive(Clone)]
struct FixedClock(i64);

impl Clock for FixedClock {
    fn now(&self) -> i64 {
        self.0
    }
}

#[derive(Clone)]
struct LocalOnly;

impl Transport for LocalOnly {
    async fn post(&self, _: &str, _: Value) -> Result<Value, ErrorCode> {
        Err(ErrorCode::AdmTargetUnavailable)
    }
}

async fn status_cases(pool: &PgPool) -> TestResult {
    let fixture: Value = serde_json::from_str(FIXTURE)?;
    let mut request: Request =
        serde_json::from_value(fixture["request"].clone()).map_err(native::debug)?;
    let clock = oteryn_admin_agent::policy::timestamp(&request.issued_at).ok_or("issued clock")?;
    let platform_key = ed25519_dalek::SigningKey::from_bytes(&[7; 32]);
    let world = u(native::WORLD);
    let policy = Policy::parse(&fixture["policy_toml"].as_str().ok_or("policy")?.replace(
        request.target.world_id.as_deref().ok_or("fixture world")?,
        &world,
    ))
    .map_err(native::debug)?;
    let config = Config::parse(&format!(
        r#"
agent_id = "test-agent"
platform_endpoint = "https://platform.example/"
mtls_certificate_path = "cert.pem"
mtls_private_key_path = "key.pem"
mtls_ca_path = "ca.pem"
signing_key_path = "signing.key"
policy_file_path = "policy.toml"
db_url_env_name = "ADMIN_TEST_DB_URL"
owner_epoch = 1
worlds = ["{world}"]
nodes = []
build_revision = "test-build"
"#
    ))
    .map_err(native::debug)?;
    let read_pool = PgPoolOptions::new()
        .after_connect(|connection, _| {
            Box::pin(async move {
                sqlx::query("SET ROLE oteryn_game_admin_read")
                    .execute(connection)
                    .await?;
                Ok(())
            })
        })
        .connect_with(pool.connect_options().as_ref().clone())
        .await?;
    let store_pool = PgPoolOptions::new()
        .after_connect(|connection, _| {
            Box::pin(async move {
                sqlx::query("SET ROLE oteryn_game_admin_agent")
                    .execute(connection)
                    .await?;
                Ok(())
            })
        })
        .connect_with(pool.connect_options().as_ref().clone())
        .await?;
    assert!(
        sqlx::query("SELECT receipt FROM game_bazaar_decisions LIMIT 1")
            .fetch_optional(&read_pool)
            .await
            .is_err()
    );
    let mut agent = Agent {
        config,
        policy,
        transport: LocalOnly,
        read_pool: Some(read_pool),
        store: PostgresStore { pool: store_pool },
        clock: FixedClock(clock),
        signing_key: ed25519_dalek::SigningKey::from_bytes(&[8; 32]),
    };
    let listing = u(200);
    let sale = u(205);
    let (asset, hold, escrow): (String, String, String) = sqlx::query_as(
        "SELECT e.item_instance_id::text, h.hold_id::text, e.escrow_id::text
         FROM game_bazaar_escrows e JOIN game_bazaar_gold_holds h USING (listing_id,sale_id)
         WHERE e.listing_id=$1::uuid AND e.sale_id=$2::uuid",
    )
    .bind(&listing)
    .bind(&sale)
    .fetch_one(pool)
    .await?;
    request.target.world_id = Some(world);
    request.target.account_ref = Some(u(40));
    request.params = json!({"listing_id":listing,"item_instance_id":asset,"sale_id":sale,
        "funding":{"currency":"GOLD","hold_id":hold,"buyer_account_id":u(60),"payout_operation_id":u(211)}});

    request.signature = sign(&request, &platform_key).map_err(native::debug)?;
    let receipt = agent.process(&request).await.map_err(native::debug)?;
    assert_eq!(receipt.status, Status::Succeeded, "{:?}", receipt.error);
    verify_signature(
        &receipt,
        &receipt.signature,
        &agent.signing_key.verifying_key(),
    )
    .map_err(native::debug)?;
    let body = serde_json::to_value(&receipt.result)?;
    assert_eq!(body["custody_id"], escrow);
    assert_eq!(body["asset_kind"], "ITEM");
    assert_eq!(body["custody_state"], "DELIVERED");
    assert_eq!(body["funding"]["hold_state"], "RELEASED");
    assert_eq!(body["funding"]["delivery_step"]["operation_id"], u(204));
    assert_eq!(body["funding"]["payout_step"]["operation_id"], u(211));
    assert!(body["funding"].get("buyer_account_id").is_none());
    assert!(body["funding"].get("amount").is_none());

    request.nonce = "AgICAgICAgICAgICAgICAg".into();
    request.signature = sign(&request, &platform_key).map_err(native::debug)?;
    let replay = agent.process(&request).await.map_err(native::debug)?;
    assert_eq!(
        serde_json::to_value(replay)?,
        serde_json::to_value(&receipt)?
    );
    let persisted: (String, Value) = sqlx::query_as(
        "SELECT l.ledger_id::text, i.result FROM admin_command_ledger l
         JOIN admin_idempotency i USING(admin_operation_id)
         WHERE l.admin_operation_id=$1::uuid AND l.status='succeeded'",
    )
    .bind(&request.admin_operation_id)
    .fetch_one(pool)
    .await?;
    assert_eq!(Some(persisted.0), receipt.game_ledger_id);
    assert_eq!(persisted.1, serde_json::to_value(&receipt)?);

    request.nonce = "AwMDAwMDAwMDAwMDAwMDAw".into();
    request.params["funding"]["buyer_account_id"] = json!(u(40));
    request.signature = sign(&request, &platform_key).map_err(native::debug)?;
    let conflict = agent.process(&request).await.map_err(native::debug)?;
    assert_eq!(
        conflict.error.map(|error| error.code),
        Some(ErrorCode::AdmIdempotencyConflict)
    );

    request.request_id = u(251);
    request.admin_operation_id.clone_from(&request.request_id);
    request.nonce = "BAQEBAQEBAQEBAQEBAQEBA".into();
    request.signature = sign(&request, &platform_key).map_err(native::debug)?;
    let mismatch = agent.process(&request).await.map_err(native::debug)?;
    assert_eq!(
        mismatch.error.map(|error| error.code),
        Some(ErrorCode::AdmTargetNotFound)
    );

    let listing = u(230);
    let sale = u(240);
    let (character, hold): (String, String) = sqlx::query_as(
        "SELECT l.character_id::text, h.hold_id::text
         FROM game_bazaar_locks l JOIN game_bazaar_gold_holds h USING (listing_id)
         WHERE l.listing_id=$1::uuid AND h.sale_id=$2::uuid",
    )
    .bind(&listing)
    .bind(&sale)
    .fetch_one(pool)
    .await?;
    request.request_id = u(252);
    request.admin_operation_id.clone_from(&request.request_id);
    request.nonce = "BQUFBQUFBQUFBQUFBQUFBQ".into();
    request.target.account_ref = Some(u(60));
    request.target.character_id = Some(character);
    request.params = json!({"listing_id":listing,"sale_id":sale,
        "funding":{"currency":"GOLD","hold_id":hold,"buyer_account_id":u(40),"payout_operation_id":u(238)}});
    request.signature = sign(&request, &platform_key).map_err(native::debug)?;
    let character_receipt = agent.process(&request).await.map_err(native::debug)?;
    assert_eq!(
        character_receipt.status,
        Status::Succeeded,
        "{:?}",
        character_receipt.error
    );
    let body = serde_json::to_value(character_receipt.result)?;
    assert_eq!(body["asset_kind"], "CHARACTER");
    assert_eq!(body["custody_state"], "UNLOCKED");
    assert_eq!(body["custody_step"]["operation_id"], u(237));
    assert_eq!(body["funding"]["delivery_step"]["operation_id"], u(236));
    assert_eq!(body["funding"]["payout_step"]["operation_id"], u(238));
    eprintln!(
        "GPO14A_PG_EXECUTED: native item and Character sales, scoped projections, durable audit and receipt replay"
    );
    Ok(())
}

fn u(id: u8) -> String {
    native::uuid_text(native::id(id))
}
