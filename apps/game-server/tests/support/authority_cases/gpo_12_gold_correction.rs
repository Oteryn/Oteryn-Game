use crate::item_transfer_postgres_cases::{Database, TestResult, configured_admin, runtime};
use serde_json::Value;
use sqlx::{Connection, PgConnection};

const REQUEST: &str = include_str!(
    "../../../../../docs/contracts/admin-control/v1/fixtures/gpo-12/request.preview.json"
);

fn owner_case(
    case: impl AsyncFnOnce(&mut PgConnection, &str) -> TestResult + Send + 'static,
) -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            (|| {
                runtime()?.block_on(async move {
                    let db = Database::create(admin, "gold_correct").await?;
                    let mut conn = PgConnection::connect(&db.url).await?;
                    let result = case(&mut conn, &db.url).await;
                    conn.close().await?;
                    db.cleanup().await?;
                    result
                })
            })()
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "gold correction owner case panicked")?
        .map_err(Into::into)
}

async fn prior_bank(conn: &mut PgConnection) -> TestResult<Value> {
    let request: Value = serde_json::from_str(REQUEST)?;
    historical_bank(conn, &request, 100).await?;
    Ok(request)
}

async fn historical_bank(conn: &mut PgConnection, request: &Value, balance: i64) -> TestResult {
    let mut tx = conn.begin().await?;
    // Import the historical chain as fixture data. The owner functions below
    // run with all production guards enabled.
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO game_account_bank_entries
           (entry_id, transaction_id, account_id, world_id, kind, amount,
            balance_before, balance_after, acting_character_id)
         VALUES ($1::text::uuid, uuidv7(), $2::text::uuid, $3::text::uuid,
                 1, $4, 0, $4, '019a8203-0405-7008-800a-0b0c0d0e0f02')",
    )
    .bind(request["params"]["source_ledger_entry_ref"].as_str())
    .bind(request["target"]["account_ref"].as_str())
    .bind(request["target"]["world_id"].as_str())
    .bind(balance)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO game_account_bank_balances VALUES ($1::text::uuid, $2::text::uuid, $3, $4::text::uuid)",
    )
    .bind(request["target"]["account_ref"].as_str())
    .bind(request["target"]["world_id"].as_str())
    .bind(balance)
    .bind(request["params"]["source_ledger_entry_ref"].as_str())
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

async fn register(
    conn: &mut PgConnection,
    request: &Value,
    direction: &str,
    cap: i64,
    evidence: &str,
) -> Result<String, sqlx::Error> {
    sqlx::query_scalar("SELECT game_register_gold_discrepancy($1::text::uuid, $2, $3, $4)::text")
        .bind(request["params"]["source_ledger_entry_ref"].as_str())
        .bind(direction)
        .bind(cap)
        .bind(evidence)
        .fetch_one(conn)
        .await
}

async fn preview(
    conn: &mut PgConnection,
    request: &Value,
    seconds: i32,
) -> Result<Value, sqlx::Error> {
    let p = &request["params"];
    sqlx::query_scalar(
        "SELECT game_preview_gold_correction($1::text::uuid, $2::text::uuid,
            $3, $4, $5::text::uuid, $6::text::uuid, $7::text::bigint,
            $8::text::uuid, $9::text::uuid, clock_timestamp() + make_interval(secs => $10::int))",
    )
    .bind(request["target"]["world_id"].as_str())
    .bind(request["target"]["account_ref"].as_str())
    .bind(p["currency"].as_str())
    .bind(p["delta_gold"].as_i64())
    .bind(p["expected_bank_revision"].as_str())
    .bind(p["discrepancy_id"].as_str())
    .bind(p["expected_discrepancy_revision"].as_str())
    .bind(p["source_ledger_entry_ref"].as_str())
    .bind(p["correction_line_id"].as_str())
    .bind(seconds)
    .fetch_one(conn)
    .await
}

#[test]
fn gold_correction_repeat_provenance_intake_returns_same_discrepancy() -> TestResult {
    owner_case(async |conn, _| {
        let request = prior_bank(conn).await?;
        let first = register(conn, &request, "CREDIT", 40, "review:812").await?;
        let repeated = register(conn, &request, "CREDIT", 40, "review:813").await?;
        assert_eq!(first, repeated);
        let conflict = register(conn, &request, "CREDIT", 41, "review:814")
            .await
            .err()
            .ok_or("conflicting source verification was registered")?;
        assert_eq!(
            conflict
                .as_database_error()
                .and_then(|err| err.code())
                .as_deref(),
            Some("23505")
        );
        let (retained, count): (String, i64) =
            sqlx::query_as("SELECT min(evidence_ref), count(*) FROM game_gold_discrepancies")
                .fetch_one(conn)
                .await?;
        assert_eq!((retained.as_str(), count), ("review:812", 1));
        Ok(())
    })
}

#[test]
fn gold_correction_preview_reports_restricted_impact_without_writes() -> TestResult {
    owner_case(async |conn, _| {
        let mut request = prior_bank(conn).await?;
        request["params"]["discrepancy_id"] = register(conn, &request, "CREDIT", 40, "review:812")
            .await?
            .into();
        let actual = preview(conn, &request, 60).await?;
        let mut expected: Value = serde_json::from_str(include_str!(
            "../../../../../docs/contracts/admin-control/v1/fixtures/gpo-12/result.previewed.json"
        ))?;
        expected["result"]["discrepancy_id"] = request["params"]["discrepancy_id"].clone();
        assert_eq!(actual, expected);
        let facts: (i64, i64, i64, i64) = sqlx::query_as(
            "SELECT b.balance, d.remaining_gold, d.revision,
                    (SELECT count(*) FROM game_account_bank_entries)
             FROM game_account_bank_balances b CROSS JOIN game_gold_discrepancies d",
        )
        .fetch_one(conn)
        .await?;
        assert_eq!(facts, (100, 40, 1, 1));
        eprintln!("GPO12_OWNER_PG_EXECUTED previewed");
        Ok(())
    })
}

async fn registered_credit(conn: &mut PgConnection) -> TestResult<Value> {
    let mut request = prior_bank(conn).await?;
    request["params"]["discrepancy_id"] = register(conn, &request, "CREDIT", 40, "review:812")
        .await?
        .into();
    Ok(request)
}

macro_rules! refuses {
    ($conn:expr, $request:expr, $seconds:expr, $file:literal) => {{
        let actual = preview($conn, $request, $seconds).await?;
        let expected: Value = serde_json::from_str(include_str!(concat!(
            "../../../../../docs/contracts/admin-control/v1/fixtures/gpo-12/refusal.",
            $file,
            ".json"
        )))?;
        assert_eq!(actual, expected);
    }};
}

#[test]
fn gold_correction_preview_rejects_wrong_world_and_unknown_ledger_provenance() -> TestResult {
    owner_case(async |conn, _| {
        let request = registered_credit(conn).await?;
        let mut wrong_world = request.clone();
        wrong_world["target"]["world_id"] = "2b020304-0506-7008-800a-0b0c0d0e0f2b".into();
        refuses!(conn, &wrong_world, 60, "ledger_provenance_unverified");

        let mut wrong_entry = request;
        wrong_entry["params"]["source_ledger_entry_ref"] =
            "019a8203-0405-7008-800a-0b0c0d0e0f03".into();
        refuses!(conn, &wrong_entry, 60, "ledger_provenance_unverified");
        let err = register(conn, &wrong_entry, "CREDIT", 40, "review:813")
            .await
            .err()
            .ok_or("unverified source registered")?;
        assert_eq!(
            err.as_database_error()
                .and_then(|err| err.code())
                .as_deref(),
            Some("23503")
        );
        Ok(())
    })
}

#[test]
fn gold_correction_preview_rejects_expired_window_and_stale_revisions() -> TestResult {
    owner_case(async |conn, _| {
        let request = registered_credit(conn).await?;
        refuses!(conn, &request, -1, "adm_expired");

        let mut stale_bank = request.clone();
        stale_bank["params"]["expected_bank_revision"] =
            "019a8203-0405-7008-800a-0b0c0d0e0f03".into();
        refuses!(conn, &stale_bank, 60, "adm_preview_stale");

        let mut stale_discrepancy = request;
        stale_discrepancy["params"]["expected_discrepancy_revision"] = "2".into();
        refuses!(conn, &stale_discrepancy, 60, "adm_preview_stale");
        Ok(())
    })
}

#[test]
fn gold_correction_preview_rejects_bad_input_and_allowance_evasion() -> TestResult {
    owner_case(async |conn, _| {
        let request = registered_credit(conn).await?;
        let mut invalid = request.clone();
        invalid["params"]["expected_discrepancy_revision"] = "0".into();
        refuses!(conn, &invalid, 60, "adm_invalid_params");

        let mut wrong_currency = request.clone();
        wrong_currency["params"]["currency"] = "PLATFORM_COIN".into();
        refuses!(conn, &wrong_currency, 60, "currency_unsupported");

        for delta in [0, -12, i64::MIN] {
            let mut wrong_delta = request.clone();
            wrong_delta["params"]["delta_gold"] = delta.into();
            refuses!(conn, &wrong_delta, 60, "correction_limit");
        }

        let mut excessive = request;
        excessive["params"]["delta_gold"] = 41.into();
        refuses!(conn, &excessive, 60, "discrepancy_allowance_exceeded");
        excessive["params"]["correction_line_id"] = "019a8203-0405-7008-800a-0b0c0d0e0f04".into();
        refuses!(conn, &excessive, 60, "discrepancy_allowance_exceeded");
        Ok(())
    })
}

#[test]
fn gold_correction_preview_requires_explicit_database_grant() -> TestResult {
    owner_case(async |conn, _| {
        let request = registered_credit(conn).await?;
        for role in [
            "oteryn_game_runtime",
            "oteryn_game_control",
            "oteryn_game_admin_read",
        ] {
            let (intake, preview): (bool, bool) = sqlx::query_as(
                "SELECT has_function_privilege($1, 'game_register_gold_discrepancy(uuid,text,bigint,text)', 'EXECUTE'),
                        has_function_privilege($1, 'game_preview_gold_correction(uuid,uuid,text,bigint,uuid,uuid,bigint,uuid,uuid,timestamptz)', 'EXECUTE')",
            )
            .bind(role)
            .fetch_one(&mut *conn)
            .await?;
            assert!(!intake && !preview, "{role} has a default owner grant");
        }
        let mut enabled = conn.begin().await?;
        sqlx::query(
            "GRANT EXECUTE ON FUNCTION
             game_preview_gold_correction(uuid,uuid,text,bigint,uuid,uuid,bigint,uuid,uuid,timestamptz)
             TO oteryn_game_control",
        )
        .execute(&mut *enabled)
        .await?;
        sqlx::query("SET LOCAL ROLE oteryn_game_control")
            .execute(&mut *enabled)
            .await?;
        assert_eq!(
            preview(&mut enabled, &request, 60).await?["status"],
            "previewed"
        );
        let intake_denied = register(&mut enabled, &request, "CREDIT", 40, "review:813")
            .await
            .err()
            .ok_or("preview grant enabled intake")?;
        assert_eq!(
            intake_denied
                .as_database_error()
                .and_then(|err| err.code())
                .as_deref(),
            Some("42501")
        );
        enabled.rollback().await?;
        Ok(())
    })
}

async fn reserve(
    conn: &mut PgConnection,
    buyer: &Value,
    seller: &Value,
    gross: i64,
    incoming: i64,
) -> TestResult {
    sqlx::query(
        "INSERT INTO game_bazaar_gold_holds
           (hold_id, listing_id, offer_id, buyer_account_id, seller_account_id,
            world_id, purpose, revision, amount, incoming_net, state)
         VALUES (uuidv7(), uuidv7(), uuidv7(), $1::text::uuid, $2::text::uuid,
                 $3::text::uuid, 'OFFER', 1, $4, $5, 'ACTIVE')",
    )
    .bind(buyer["target"]["account_ref"].as_str())
    .bind(seller["target"]["account_ref"].as_str())
    .bind(buyer["target"]["world_id"].as_str())
    .bind(gross)
    .bind(incoming)
    .execute(conn)
    .await?;
    Ok(())
}

fn counterparty(request: &Value) -> Value {
    let mut other = request.clone();
    other["target"]["account_ref"] = "019a8203-0405-7008-800a-0b0c0d0e0f10".into();
    other["params"]["source_ledger_entry_ref"] = "019a8203-0405-7008-800a-0b0c0d0e0f11".into();
    other
}

#[test]
fn gold_correction_preview_preserves_unheld_balance_and_reserved_headroom() -> TestResult {
    owner_case(async |conn, _| {
        let mut buyer = prior_bank(conn).await?;
        let mut seller = counterparty(&buyer);
        let seller_revision = seller["params"]["source_ledger_entry_ref"].clone();
        seller["params"]["expected_bank_revision"] = seller_revision;
        historical_bank(conn, &seller, 999_999_999_910).await?;
        reserve(conn, &buyer, &seller, 82, 80).await?;

        buyer["params"]["delta_gold"] = (-19).into();
        buyer["params"]["discrepancy_id"] = register(conn, &buyer, "DEBIT", 40, "review:812")
            .await?
            .into();
        refuses!(conn, &buyer, 60, "unheld_balance_insufficient");

        seller["params"]["discrepancy_id"] = register(conn, &seller, "CREDIT", 40, "review:813")
            .await?
            .into();
        refuses!(conn, &seller, 60, "bank_headroom_insufficient");
        let facts: (i64, i64) =
            sqlx::query_as("SELECT amount, incoming_net FROM game_bazaar_gold_holds")
                .fetch_one(conn)
                .await?;
        assert_eq!(facts, (82, 80));
        Ok(())
    })
}

#[test]
fn gold_correction_preview_uses_the_current_bank_writer_lock() -> TestResult {
    owner_case(async |conn, url| {
        let request = registered_credit(conn).await?;
        let mut other = PgConnection::connect(url).await?;
        let mut writer = other.begin().await?;
        sqlx::query("SELECT balance FROM game_account_bank_balances FOR UPDATE")
            .fetch_one(&mut *writer)
            .await?;
        refuses!(conn, &request, 60, "adm_busy");
        writer.rollback().await?;
        assert_eq!(preview(conn, &request, 60).await?["status"], "previewed");
        Ok(())
    })
}
