use crate::bestiary_postgres_harness::{Harness, TestResult, runtime};
use oteryn_gameplay_domain::domain::bosstiary::remove_fee;
use oteryn_gameplay_domain::domain::forge_dust::{DUST_LIMIT_UPGRADES_MAX, DustLimit};
use oteryn_gameplay_domain::domain::guild::{GUILD_INVITATIONS_MAX, TARGET_INVITATIONS_MAX};
use sqlx::{Acquire, Postgres, Transaction};

type Sweep = for<'a> fn(&'a Harness) -> std::pin::Pin<Box<dyn Future<Output = TestResult> + 'a>>;

#[test]
fn boss_slot_removal_fee_sql_rust_parity() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    run(admin, "boss_slot_remove_parity", |h| {
        Box::pin(boss_slot_sweep(h))
    })
}

#[test]
fn forge_dust_upgrade_count_sql_rust_parity() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    run(admin, "dust_count_parity", |h| {
        Box::pin(dust_count_sweep(h))
    })
}

#[test]
fn guild_invitation_caps_sql_rust_parity() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    run(admin, "guild_invitation_parity", |h| {
        Box::pin(guild_invitation_sweep(h))
    })
}

fn run(admin: String, tag: &'static str, sweep: Sweep) -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            (|| -> TestResult {
                runtime()?.block_on(async {
                    let harness = Harness::create(admin, tag, true).await?;
                    let result = sweep(&harness).await;
                    let cleanup = harness.cleanup().await;
                    result.and(cleanup)
                })
            })()
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "formula parity worker panicked")?
        .map_err(Into::into)
}

// Attach the installed trigger to a small projection of its input tables. A
// transaction-local search path makes its proof dependencies come from this
// fixture while leaving the installed body and the real tables intact.
async fn isolated(h: &Harness) -> Result<Transaction<'_, Postgres>, sqlx::Error> {
    let mut transaction = h.pool.begin().await?;
    sqlx::query("SET LOCAL search_path = pg_catalog, pg_temp, public")
        .execute(&mut *transaction)
        .await?;
    Ok(transaction)
}

fn mismatch(error: sqlx::Error, message: &str) -> TestResult {
    let database = error.as_database_error().ok_or_else(|| error.to_string())?;
    assert_eq!(database.code().as_deref(), Some("23514"));
    assert_eq!(database.message(), message);
    Ok(())
}

async fn boss_slot_sweep(h: &Harness) -> TestResult {
    let mut tx = isolated(h).await?;
    sqlx::raw_sql("
        CREATE TEMP TABLE game_character_boss_slots(character_id uuid, state jsonb);
        CREATE TEMP TABLE game_character_boss_slot_operations(
            character_id uuid, occurrence_id uuid, ordinal bigint,
            request bytea, state_before jsonb, state_after jsonb, fee_gold bigint,
            fee_transaction_id uuid, created_xact_id xid8 DEFAULT pg_current_xact_id()
        );
        CREATE TEMP TABLE game_item_fee_burns(
            transaction_id uuid, character_id uuid, cause_kind integer,
            cause_occurrence_id uuid, fee_gold_units bigint, created_xact_id xid8 DEFAULT pg_current_xact_id()
        );
        CREATE TRIGGER verify_boss_slot_fee AFTER INSERT ON game_character_boss_slot_operations
            FOR EACH ROW WHEN (NEW.ordinal > 1) EXECUTE FUNCTION public.game_boss_slots_proven();
    ").execute(&mut *tx).await?;
    const INSERT: &str = "
        INSERT INTO game_character_boss_slot_operations
            (character_id, occurrence_id, ordinal, request, state_before, state_after, fee_gold, fee_transaction_id)
        VALUES ('00000000-0000-0000-0000-000000000001', '00000000-0000-0000-0000-000000000002',
                2, decode('02','hex'), $1, $2, $3, '00000000-0000-0000-0000-000000000003')";
    // Counter zero has no persisted state. Every reachable u8 counter is tested.
    for counter in 1..=u8::MAX {
        let before = serde_json::json!({"epoch":1,"removals":counter});
        let after = serde_json::json!({"epoch":1,"removals":counter.saturating_add(1)});
        let fee = i64::try_from(remove_fee(counter))?;
        let mut case = tx.begin().await?;
        sqlx::query(
            "
            INSERT INTO game_character_boss_slot_operations
                (character_id, ordinal, state_after)
            VALUES ('00000000-0000-0000-0000-000000000001', 1, $1)",
        )
        .bind(&before)
        .execute(&mut *case)
        .await?;
        sqlx::query("INSERT INTO game_character_boss_slots VALUES ('00000000-0000-0000-0000-000000000001',$1)")
            .bind(&after).execute(&mut *case).await?;
        // Back both quotes with a matching debit so only the formula can reject the mutation.
        sqlx::query("
            INSERT INTO game_item_fee_burns(transaction_id, character_id, cause_kind, cause_occurrence_id, fee_gold_units)
            SELECT '00000000-0000-0000-0000-000000000003', '00000000-0000-0000-0000-000000000001', 16,
                   '00000000-0000-0000-0000-000000000002', amount
            FROM unnest(ARRAY[$1::bigint, $1+1]) amount")
            .bind(fee).execute(&mut *case).await?;
        let mut invalid = case.begin().await?;
        let result = sqlx::query(INSERT)
            .bind(&before)
            .bind(&after)
            .bind(fee + 1)
            .execute(&mut *invalid)
            .await;
        invalid.rollback().await?;
        mismatch(
            result
                .err()
                .ok_or_else(|| format!("boss counter {counter} accepted fee {}", fee + 1))?,
            "Boss slot operation chain or fee mismatch",
        )?;
        sqlx::query(INSERT)
            .bind(&before)
            .bind(&after)
            .bind(fee)
            .execute(&mut *case)
            .await
            .map_err(|error| format!("boss counter {counter}, fee {fee}: {error}"))?;
        case.rollback().await?;
    }
    tx.rollback().await?;
    Ok(())
}

async fn dust_count_sweep(h: &Harness) -> TestResult {
    let mut tx = isolated(h).await?;
    sqlx::raw_sql(
        "
        CREATE TEMP TABLE game_character_forge_dust_entries(
            kind text, cause text, character_id int, cause_occurrence_id int,
            transaction_id int, dust_limit_before int
        );
        CREATE TEMP TABLE game_forge_reservations(
            character_id int, occurrence_id int, transaction_id int,
            intent bytea, expected_dust_upgrade_count int, work_units_used int
        );
        CREATE TEMP TABLE game_forge_dust_limit_reservations(
            character_id int, occurrence_id int, work_units_used int
        );
        CREATE TEMP TABLE game_forge_operations(character_id int, occurrence_id int, applied bool);
        ALTER FUNCTION public.game_forge_dust_source_proven() SET search_path FROM CURRENT;
        CREATE TRIGGER verify_dust_count AFTER INSERT ON game_character_forge_dust_entries
            FOR EACH ROW EXECUTE FUNCTION public.game_forge_dust_source_proven();
        INSERT INTO game_forge_dust_limit_reservations VALUES (1, 1, 1);
    ",
    )
    .execute(&mut *tx)
    .await?;
    const INSERT: &str = "
        INSERT INTO game_character_forge_dust_entries VALUES ('LIMIT_RAISE','forge_dust_limit',1,1,1,$1)";
    for count in 0..=DUST_LIMIT_UPGRADES_MAX {
        let limit = i32::from(DustLimit::from_upgrade_count(count)?.get());
        let mut case = tx.begin().await?;
        sqlx::query("INSERT INTO game_forge_reservations VALUES(1,1,1,decode('07','hex'),$1,1)")
            .bind(i32::from(count) + 1)
            .execute(&mut *case)
            .await?;
        let mut invalid = case.begin().await?;
        let result = sqlx::query(INSERT).bind(limit).execute(&mut *invalid).await;
        invalid.rollback().await?;
        mismatch(
            result
                .err()
                .ok_or_else(|| format!("dust limit {limit} accepted another stage"))?,
            "legacy DustLimit cannot change a conflicting or terminal Forge occurrence",
        )?;
        sqlx::query("UPDATE game_forge_reservations SET expected_dust_upgrade_count=$1")
            .bind(i32::from(count))
            .execute(&mut *case)
            .await?;
        sqlx::query(INSERT)
            .bind(limit)
            .execute(&mut *case)
            .await
            .map_err(|error| format!("dust limit {limit}, upgrade count {count}: {error}"))?;
        case.rollback().await?;
    }
    tx.rollback().await?;
    Ok(())
}

async fn guild_invitation_sweep(h: &Harness) -> TestResult {
    let mut tx = isolated(h).await?;
    sqlx::raw_sql(
        "
        CREATE TEMP TABLE game_guild_invitations(guild_id int, character_id int, candidate bool);
        ALTER FUNCTION public.game_guild_invitation_caps() SET search_path FROM CURRENT;
        CREATE TRIGGER verify_invitation_caps AFTER INSERT ON game_guild_invitations
            FOR EACH ROW WHEN (NEW.candidate) EXECUTE FUNCTION public.game_guild_invitation_caps();
    ",
    )
    .execute(&mut *tx)
    .await?;
    let guild_limit = i32::try_from(GUILD_INVITATIONS_MAX)?;
    let target_limit = i32::try_from(TARGET_INVITATIONS_MAX)?;
    let counts = (0..=guild_limit)
        .map(|count| (count, 0))
        .chain((1..=target_limit).map(|count| (0, count)))
        .chain([
            (guild_limit - 1, target_limit - 1),
            (guild_limit, target_limit),
        ]);
    for (guild_count, target_count) in counts {
        let mut case = tx.begin().await?;
        sqlx::query(
            "
            INSERT INTO game_guild_invitations
            SELECT 1, member + 1, false FROM generate_series(1, $1::int) member
            UNION ALL SELECT guild + 1, 1, false FROM generate_series(1, $2::int) guild",
        )
        .bind(guild_count)
        .bind(target_count)
        .execute(&mut *case)
        .await?;
        let result = sqlx::query("INSERT INTO game_guild_invitations VALUES(1,1,true)")
            .execute(&mut *case)
            .await;
        case.rollback().await?;
        if guild_count >= guild_limit || target_count >= target_limit {
            mismatch(
                result.err().ok_or_else(|| {
                    format!(
                        "guild {guild_count}, target {target_count} accepted over-cap invitation"
                    )
                })?,
                "Guild invitation row cap exceeded",
            )?;
        } else {
            result
                .map_err(|error| format!("guild {guild_count}, target {target_count}: {error}"))?;
        }
    }
    tx.rollback().await?;
    Ok(())
}
