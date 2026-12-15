use crate::bestiary_postgres_harness::{Harness, TestResult, runtime};
use oteryn_gameplay_domain::domain::bosstiary::remove_fee;
use oteryn_gameplay_domain::domain::forge_dust::{DUST_LIMIT_UPGRADES_MAX, DustLimit};
use oteryn_gameplay_domain::domain::guild::{GUILD_INVITATIONS_MAX, TARGET_INVITATIONS_MAX};
use sqlx::{Acquire, Postgres, Transaction};

type Sweep = for<'a> fn(&'a Harness) -> std::pin::Pin<Box<dyn Future<Output = TestResult> + 'a>>;

/// Only an absent admin URL skips the case; a URL that is not Unicode is an error.
fn admin_url() -> TestResult<Option<String>> {
    match std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") {
        Ok(admin) => Ok(Some(admin)),
        Err(std::env::VarError::NotPresent) => Ok(None),
        Err(error) => Err(error.into()),
    }
}

#[test]
fn boss_slot_removal_fee_sql_rust_parity() -> TestResult {
    let Some(admin) = admin_url()? else {
        return Ok(());
    };
    run(admin, "boss_slot_remove_parity", |h| {
        Box::pin(boss_slot_sweep(h))
    })
}

#[test]
fn forge_dust_upgrade_count_sql_rust_parity() -> TestResult {
    let Some(admin) = admin_url()? else {
        return Ok(());
    };
    run(admin, "dust_count_parity", |h| {
        Box::pin(dust_count_sweep(h))
    })
}

#[test]
fn guild_invitation_caps_sql_rust_parity() -> TestResult {
    let Some(admin) = admin_url()? else {
        return Ok(());
    };
    run(admin, "guild_invitation_parity", |h| {
        Box::pin(guild_invitation_sweep(h))
    })
}

#[test]
fn formula_constraints_are_active_for_runtime_writes() -> TestResult {
    let Some(admin) = admin_url()? else {
        return Ok(());
    };
    run(admin, "formula_constraints", |h| {
        Box::pin(formula_constraints(h))
    })
}

async fn formula_constraints(h: &Harness) -> TestResult {
    // pg_trigger event bits. Every binding is an AFTER ROW constraint trigger.
    const ROW_INSERT: i16 = 1 | 4;
    const ROW_INSERT_UPDATE: i16 = ROW_INSERT | 16;
    for (table, name, function, events) in [
        (
            "game_character_boss_slot_operations",
            "game_boss_slot_operations_proven",
            "game_boss_slots_proven()",
            ROW_INSERT,
        ),
        (
            "game_character_boss_slots",
            "game_boss_slots_proven",
            "game_boss_slots_proven()",
            ROW_INSERT_UPDATE,
        ),
        (
            "game_character_forge_dust_entries",
            "game_forge_dust_source_proven",
            "game_forge_dust_source_proven()",
            ROW_INSERT,
        ),
        (
            "game_guild_invitations",
            "game_guild_invitation_caps",
            "game_guild_invitation_caps()",
            ROW_INSERT,
        ),
    ] {
        let installed: bool = sqlx::query_scalar(
            "
            SELECT EXISTS(
                SELECT FROM pg_catalog.pg_trigger
                WHERE tgrelid = pg_catalog.to_regclass('public.' || $1)
                  AND tgname = $2
                  AND tgfoid = pg_catalog.to_regprocedure('public.' || $3)
                  AND tgtype = $4
                  AND tgenabled IN ('O', 'A')
                  AND NOT tgisinternal AND tgconstraint <> 0
                  AND tgdeferrable AND tginitdeferred
            )",
        )
        .bind(table)
        .bind(name)
        .bind(function)
        .bind(events)
        .fetch_one(&h.pool)
        .await?;
        assert!(
            installed,
            "{table}.{name} runs the expected guard at transaction completion"
        );
    }
    Ok(())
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
                2, set_byte(decode('00','hex'), 0, $4), $1, $2, $3, '00000000-0000-0000-0000-000000000003')";
    // Persisted counters start at one. Cover both operation types across daily resets.
    for (counter, reset, removing) in (1..=u8::MAX).flat_map(|counter| {
        [(false, false), (false, true), (true, false), (true, true)]
            .map(move |(reset, removing)| (counter, reset, removing))
    }) {
        let current = if reset { 1 } else { counter };
        let before = serde_json::json!({"epoch":1,"removals":counter});
        let after = serde_json::json!({
            "epoch": 1 + u8::from(reset),
            "removals": current.saturating_add(u8::from(removing)),
        });
        let fee = if removing {
            i64::try_from(remove_fee(current))?
        } else {
            0
        };
        let operation = if removing { 2_i32 } else { 1 };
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
        // The quote agrees with both the recorded debit and the removal counter.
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
            .bind(operation)
            .execute(&mut *invalid)
            .await;
        invalid.rollback().await?;
        mismatch(
            result.err().ok_or_else(|| {
                format!("boss slot {counter}/{reset}/{removing} must agree with fee {fee}")
            })?,
            "Boss slot operation chain or fee mismatch",
        )?;
        sqlx::query(INSERT)
            .bind(&before)
            .bind(&after)
            .bind(fee)
            .bind(operation)
            .execute(&mut *case)
            .await
            .map_err(|error| {
                format!("boss slot {counter}/{reset}/{removing}, fee {fee}: {error}")
            })?;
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
            transaction_id int, dust_limit_before int, dust_limit_after int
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
        INSERT INTO game_character_forge_dust_entries VALUES ('LIMIT_RAISE','forge_dust_limit',1,1,1,$1,$1+20)";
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
            result.err().ok_or_else(|| {
                format!("dust limit {limit} agrees with its recorded upgrade count")
            })?,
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
        CREATE TEMP TABLE invitation_candidate(guild_id int, character_id int);
        CREATE TEMP VIEW game_guild_invitations AS
            SELECT 1 AS guild_id, 1 AS character_id
            UNION ALL
            SELECT 1, member + 1
            FROM generate_series(1, current_setting('oteryn_test.guild_rows')::int) member
            UNION ALL
            SELECT guild + 1, 1
            FROM generate_series(1, current_setting('oteryn_test.target_rows')::int) guild;
        ALTER FUNCTION public.game_guild_invitation_caps() SET search_path FROM CURRENT;
        CREATE CONSTRAINT TRIGGER verify_invitation_caps AFTER INSERT ON invitation_candidate
            DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION public.game_guild_invitation_caps();

        CREATE FUNCTION pg_temp.invitation_within_caps(guild_rows int, target_rows int)
        RETURNS boolean LANGUAGE plpgsql VOLATILE AS $case$
        BEGIN
            PERFORM set_config('oteryn_test.guild_rows', guild_rows::text, true);
            PERFORM set_config('oteryn_test.target_rows', target_rows::text, true);
            BEGIN
                INSERT INTO invitation_candidate VALUES (1, 1);
                SET CONSTRAINTS verify_invitation_caps IMMEDIATE;
                SET CONSTRAINTS verify_invitation_caps DEFERRED;
                RETURN true;
            EXCEPTION WHEN check_violation THEN
                IF SQLERRM <> 'Guild invitation row cap exceeded' THEN RAISE; END IF;
                RETURN false;
            END;
        END $case$;
        ",
    ).execute(&mut *tx).await?;
    let guild_limit = i32::try_from(GUILD_INVITATIONS_MAX)?;
    let target_limit = i32::try_from(TARGET_INVITATIONS_MAX)?;
    let observed: Vec<(i32, i32, bool)> = sqlx::query_as(
        "
        SELECT g.count, t.count, pg_temp.invitation_within_caps(g.count, t.count)
        FROM generate_series(0, $1::int) AS g(count)
        CROSS JOIN generate_series(0, $2::int) AS t(count)
        ORDER BY g.count, t.count",
    )
    .bind(guild_limit)
    .bind(target_limit)
    .fetch_all(&mut *tx)
    .await?;
    let expected = (0..=guild_limit).flat_map(|guild| {
        (0..=target_limit)
            .map(move |target| (guild, target, guild < guild_limit && target < target_limit))
    });
    assert_eq!(
        observed.len(),
        usize::try_from(guild_limit + 1)? * usize::try_from(target_limit + 1)?
    );
    for (actual, expected) in observed.into_iter().zip(expected) {
        assert_eq!(
            actual, expected,
            "invitation outcome agrees with both Rust limits"
        );
    }
    tx.rollback().await?;
    Ok(())
}
