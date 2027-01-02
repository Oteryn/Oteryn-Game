use super::{Database, TestResult, id, uuid};
use crate::domain::charm::{CharmSlotEntitlement, reset_all_fee};
use sqlx::{Connection, PgConnection};

#[test]
fn charm_reset_price_commits_at_every_level_for_free_and_expansion() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            let result = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|error| error.to_string())?
                .block_on(async {
                    let db = Database::create(admin.clone(), "charm_price").await?;
                    let prices = sweep(&db.url).await;
                    db.cleanup().await?;
                    prices?;
                    super::charm_state_postgres_cases::assert_paid_reset_at_level_101(admin).await
                });
            result.map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "charm price scenario panicked")?
        .map_err(Into::into)
}

async fn sweep(url: &str) -> TestResult {
    let mut connection = PgConnection::connect(url).await?;
    let free = uuid(id(41));
    let expansion = uuid(id(44));
    let mut seed = connection.begin().await?;
    sqlx::raw_sql(
        "SET LOCAL session_replication_role = replica;
         INSERT INTO game_character_interpretations VALUES
         (1,'profile-1','ruleset-1','content-1','starter-1',1);",
    )
    .execute(&mut *seed)
    .await?;
    for (principal, account, name) in [
        (&free, id(40), "Free Hero"),
        (&expansion, id(45), "Expansion Hero"),
    ] {
        let account = uuid(account);
        sqlx::query("INSERT INTO game_character_account_guards VALUES ($1::uuid)")
            .bind(&account)
            .execute(&mut *seed)
            .await?;
        sqlx::query(
            "INSERT INTO game_character_roots
                 (character_id, account_id, world_id, lifecycle, character_revision,
                  profile_revision, ruleset_revision, content_revision, starter_template_revision, name)
             VALUES ($1::uuid,$2::uuid,$3::uuid,1,1,'profile-1','ruleset-1','content-1','starter-1',$4)",
        )
        .bind(principal)
        .bind(account)
        .bind(uuid(id(42)))
        .bind(name)
        .execute(&mut *seed)
        .await?;
    }
    seed.commit().await?;
    sqlx::query("INSERT INTO game_character_charm_expansions(character_id) VALUES ($1::uuid)")
        .bind(&expansion)
        .execute(&mut connection)
        .await?;

    // This temporary table has no generation trigger. Supply a prior reset revision for the paid sweep.
    // Isolate the price check from the independent item-burn and revision guards. Use the
    // migrated receipt shape and the exact function wired to the production constraint trigger.
    sqlx::query(
        "CREATE TEMP TABLE charm_price_cases (LIKE game_character_charm_receipts INCLUDING ALL)",
    )
    .execute(&mut connection)
    .await?;
    let definition: String = sqlx::query_scalar(
        "SELECT pg_get_triggerdef(oid) FROM pg_trigger
         WHERE tgrelid='game_character_charm_receipts'::regclass
           AND tgname='game_character_charm_reset_proven' AND tgenabled='O'",
    )
    .fetch_one(&mut connection)
    .await?;
    let definition = definition
        .replace(
            "ON public.game_character_charm_receipts ",
            "ON charm_price_cases ",
        )
        .replace("ON game_character_charm_receipts ", "ON charm_price_cases ");
    if !definition.contains("ON charm_price_cases ") {
        return Err("unexpected charm reset trigger shape".into());
    }
    sqlx::query(sqlx::AssertSqlSafe(definition))
        .execute(&mut connection)
        .await?;

    for (principal, level, fee, expected_code) in [
        (None, 1, Some(100_000), "23502"),
        (Some(free.as_str()), 0, Some(100_000), "23514"),
        (Some(free.as_str()), 1, Some(0), "23514"),
        (Some(free.as_str()), 1, Some(75_000), "23514"),
        (Some(expansion.as_str()), 1, Some(100_000), "23514"),
        (Some(expansion.as_str()), 100, Some(75_001), "23514"),
    ] {
        let result = commit_price(&mut connection, principal, level, fee).await;
        let code = result
            .as_ref()
            .err()
            .and_then(sqlx::Error::as_database_error)
            .and_then(|error| error.code());
        assert_eq!(
            code.as_deref(),
            Some(expected_code),
            "{principal:?} level {level}, fee {fee:?}"
        );
    }

    for (character, entitlement) in [
        (free, CharmSlotEntitlement::Free),
        (expansion, CharmSlotEntitlement::CharmExpansion),
    ] {
        for level in 1..=2_000 {
            let rust_fee =
                reset_all_fee(level, entitlement).ok_or("valid level has no Rust price")?;
            let sql_fee = commit_price(
                &mut connection,
                Some(&character),
                i64::try_from(level)?,
                Some(i64::try_from(rust_fee)?),
            )
            .await;
            assert_eq!(
                sql_fee.as_ref().ok().copied(),
                Some(i64::try_from(rust_fee)?),
                "level {level}, {entitlement:?}: {sql_fee:?}"
            );
        }
    }
    Ok(())
}

async fn commit_price(
    connection: &mut PgConnection,
    principal: Option<&str>,
    level: i64,
    fee: Option<i64>,
) -> Result<i64, sqlx::Error> {
    let mut tx = connection.begin().await?;
    let stored = sqlx::query_scalar(
        "INSERT INTO charm_price_cases
             (charm_occurrence_id,command_binding,catalogue_digest,catalogue_revision,
              character_id,original_character_revision,committed_character_revision,
              level_before,level_after,experience_before,experience_after,command_kind,
              charm_key,charm_category,fee_transaction_id,fee_gold_units,reset_generation,
              profile_revision,ruleset_revision,content_revision,simulation_revision,
              evidence_revision,declaration_revision,policy_revision,reward_revision,committed_at)
         VALUES
             (game_character_uuid_v7(),decode(repeat('ab',33),'hex'),decode(repeat('ab',32),'hex'),'content-1',
              $1::uuid,$2::bigint+1,$2::bigint+2,$2,$2,0,0,4,
              'oteryn:charm.reset_all',1,game_character_uuid_v7(),$3,1,
              'profile-1','ruleset-1','content-1','simulation-1',
              'evidence-1','declaration-1','policy-1','reward-1',1)
         RETURNING fee_gold_units",
    )
    .bind(principal)
    .bind(level)
    .bind(fee)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(stored)
}
