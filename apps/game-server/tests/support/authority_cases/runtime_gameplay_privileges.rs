//! Runtime grant checks for 4244's guarded identity-column locks, the bed sleep
//! receipt read and the fenced death backpack-slot removal (3081).
use crate::bestiary_postgres_harness as fixture;

#[test]
fn runtime_gameplay_privileges_postgres() -> fixture::TestResult {
    let Some(admin) = fixture::configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            fixture::runtime()
                .map_err(fixture::debug)?
                .block_on(async {
                    let h = fixture::Harness::create(admin, "runtime_gameplay_privileges", true)
                        .await?;
                    let result = async {
                        exercise_identity_column_grants(&h).await?;
                        exercise_bed_receipt_read(&h).await?;
                        exercise_slot_removal(&h).await
                    }
                    .await;
                    h.cleanup().await?;
                    result
                })
                .map_err(fixture::debug)
        })?
        .join()
        .map_err(|_| "gameplay privilege test thread failed")??;
    Ok(())
}

/// The runtime may lock each guarded row through exactly one identity column and
/// holds no table-wide UPDATE or DELETE on these tables.
async fn exercise_identity_column_grants(h: &fixture::Harness) -> fixture::TestResult {
    for (table, column) in [
        ("game_activity_handoff_participants", "handoff_id"),
        ("game_activity_runtime_entries", "handoff_id"),
        ("game_activity_runtime_placements", "handoff_id"),
        ("game_activity_transfer_recoveries", "recovery_grant_nonce"),
        ("game_character_blessings", "character_id"),
        ("game_character_death_receipts", "death_occurrence_id"),
        ("game_character_pending_respawns", "character_id"),
        ("game_character_viola_book_cycles", "character_id"),
        ("game_item_container_slots", "character_id"),
        ("game_rotten_bak_phase_origins", "handoff_id"),
    ] {
        let table_update: bool = sqlx::query_scalar(
            "SELECT has_table_privilege('oteryn_game_runtime',$1,'UPDATE')",
        )
        .bind(table)
        .fetch_one(&h.pool)
        .await?;
        assert!(!table_update, "{table}: runtime holds table-wide UPDATE");
        let runtime_update: Vec<String> = sqlx::query_scalar(
            "SELECT attname::text FROM pg_attribute
             WHERE attrelid=$1::regclass AND attnum>0 AND NOT attisdropped
             AND has_column_privilege('oteryn_game_runtime',attrelid,attnum,'UPDATE')
             ORDER BY attnum",
        )
        .bind(table)
        .fetch_all(&h.pool)
        .await?;
        assert_eq!(runtime_update, [column], "{table}");
    }
    let slot_delete: bool = sqlx::query_scalar(
        "SELECT has_table_privilege('oteryn_game_runtime','game_item_container_slots','DELETE')",
    )
    .fetch_one(&h.pool)
    .await?;
    assert!(!slot_delete, "runtime must remove slots only via the death proof");
    Ok(())
}

async fn exercise_bed_receipt_read(h: &fixture::Harness) -> fixture::TestResult {
    for signature in [
        "game_house_bed_sleep_receipted(uuid,numeric)",
        "game_player_death_container_slot_remove(uuid)",
    ] {
        let executes: (bool, bool) = sqlx::query_as(
            "SELECT has_function_privilege('oteryn_game_runtime',p.oid,'EXECUTE'),
                    EXISTS(SELECT 1 FROM aclexplode(p.proacl) a
                           WHERE a.grantee=0 AND a.privilege_type='EXECUTE')
             FROM pg_proc p WHERE p.oid=$1::regprocedure",
        )
        .bind(signature)
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(executes, (true, false), "{signature}");
    }
    let receipts_readable: bool = sqlx::query_scalar(
        "SELECT has_table_privilege('oteryn_game_runtime','game_house_bed_sleep_receipts','SELECT')",
    )
    .fetch_one(&h.pool)
    .await?;
    assert!(!receipts_readable, "the receipt table stays owned by the sleep writer");
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL ROLE oteryn_game_runtime")
        .execute(&mut *tx)
        .await?;
    let replayed: bool =
        sqlx::query_scalar("SELECT game_house_bed_sleep_receipted(encode($1,'hex')::uuid,1)")
            .bind(fixture::id(fixture::SESSION).as_slice())
            .fetch_one(&mut *tx)
            .await?;
    assert!(!replayed);
    tx.rollback().await?;
    Ok(())
}

async fn exercise_slot_removal(h: &fixture::Harness) -> fixture::TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL ROLE oteryn_game_runtime")
        .execute(&mut *tx)
        .await?;
    let refused = sqlx::query("SELECT game_player_death_container_slot_remove(encode($1,'hex')::uuid)")
        .bind(fixture::id(74).as_slice())
        .execute(&mut *tx)
        .await;
    assert_eq!(
        refused
            .as_ref()
            .err()
            .and_then(sqlx::Error::as_database_error)
            .and_then(sqlx::error::DatabaseError::code)
            .as_deref(),
        Some("23514"),
        "unproven death-slot removal must reach the same-transaction record guard: {refused:?}"
    );
    tx.rollback().await?;
    println!("POSTGRES_CASE_COMPLETED runtime_gameplay_privileges");
    Ok(())
}
