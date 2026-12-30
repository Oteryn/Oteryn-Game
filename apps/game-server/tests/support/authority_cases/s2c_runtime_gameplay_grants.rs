//! Runtime and control grants on guarded gameplay tables and functions, and a
//! runtime bed-sleep receipt read through its definer function.
use crate::bestiary_postgres_harness::{self as fixture, Harness, TestResult, debug, id};

#[test]
fn runtime_gameplay_grants_match_the_guarded_matrix_postgres() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            fixture::runtime()
                .map_err(debug)?
                .block_on(async {
                    let h = Harness::create(admin, "runtime_gameplay_grants", true).await?;
                    let result = async {
                        exercise_grants(&h).await?;
                        exercise_bed_receipt_read(&h).await
                    }
                    .await;
                    h.cleanup().await?;
                    result
                })
                .map_err(debug)
        })?
        .join()
        .map_err(|_| "runtime gameplay grants PostgreSQL worker failed")??;
    Ok(())
}

type Privileges = [bool; 4];

/// Table, the one runtime-updatable key column, then SELECT/INSERT/UPDATE/DELETE
/// for the runtime role and for the control role.
const MATRIX: [(&str, Option<&str>, Privileges, Privileges); 14] = [
    (
        "game_activity_handoff_participants",
        Some("handoff_id"),
        [true, true, false, false],
        [true, false, false, false],
    ),
    (
        "game_activity_runtime_entries",
        Some("handoff_id"),
        [true, true, false, false],
        [false, false, false, false],
    ),
    (
        "game_activity_runtime_placements",
        Some("handoff_id"),
        [true, true, false, false],
        [false, false, false, false],
    ),
    (
        "game_activity_transfer_recoveries",
        Some("recovery_grant_nonce"),
        [true, true, false, false],
        [false, false, false, false],
    ),
    (
        "game_boss_room_catalogue",
        None,
        [true, true, false, false],
        [false, false, false, false],
    ),
    (
        "game_boss_room_publications",
        None,
        [true, true, false, false],
        [true, false, false, false],
    ),
    (
        "game_character_blessings",
        Some("character_id"),
        [true, true, false, true],
        [true, false, false, false],
    ),
    (
        "game_character_death_receipts",
        Some("death_occurrence_id"),
        [true, true, false, false],
        [true, false, false, false],
    ),
    (
        "game_character_pending_respawns",
        Some("character_id"),
        [true, true, false, true],
        [true, false, false, false],
    ),
    // Find Person locks the access row FOR SHARE through the one guarded key column.
    (
        "game_character_spell_access",
        Some("character_id"),
        [true, false, false, false],
        [true, true, true, false],
    ),
    (
        "game_character_viola_book_cycles",
        Some("character_id"),
        [true, true, false, false],
        [true, false, false, false],
    ),
    (
        "game_house_bed_sleep_receipts",
        None,
        [false, false, false, false],
        [false, false, false, false],
    ),
    (
        "game_item_container_slots",
        Some("character_id"),
        [true, true, false, false],
        [true, false, false, false],
    ),
    (
        "game_rotten_bak_phase_origins",
        Some("handoff_id"),
        [true, true, false, false],
        [false, false, false, false],
    ),
];

async fn exercise_grants(h: &Harness) -> TestResult {
    for (table, update, runtime, control) in MATRIX {
        for (role, expected) in [
            ("oteryn_game_runtime", runtime),
            ("oteryn_game_control", control),
        ] {
            let grants: Vec<bool> = sqlx::query_scalar(
                "SELECT has_table_privilege($1,$2,privilege)
                 FROM unnest(ARRAY['SELECT','INSERT','UPDATE','DELETE'])
                 WITH ORDINALITY AS p(privilege,ordinal) ORDER BY ordinal",
            )
            .bind(role)
            .bind(table)
            .fetch_all(&h.pool)
            .await?;
            assert_eq!(grants, expected, "{table}: {role}");
        }
        let runtime_update: Vec<String> = sqlx::query_scalar(
            "SELECT attname::text FROM pg_attribute
             WHERE attrelid=$1::regclass AND attnum>0 AND NOT attisdropped
             AND has_column_privilege('oteryn_game_runtime',attrelid,attnum,'UPDATE')
             ORDER BY attnum",
        )
        .bind(table)
        .fetch_all(&h.pool)
        .await?;
        assert_eq!(
            runtime_update
                .iter()
                .map(String::as_str)
                .collect::<Vec<_>>(),
            update.into_iter().collect::<Vec<_>>(),
            "{table}: runtime UPDATE columns"
        );
    }
    for (signature, control) in [
        ("game_account_inbox_market_reserved(uuid)", false),
        ("game_bazaar_content_lock()", false),
        ("game_bazaar_inbox_deliver(uuid)", false),
        ("game_bazaar_inbox_lock(uuid)", false),
        ("game_bazaar_item_successor(uuid)", false),
        ("game_boss_room_catalogue_read_locked(text,boolean)", true),
        (
            "game_boss_room_publication_read_locked(uuid,text,text,bytea,bytea,bytea)",
            true,
        ),
        ("game_corpse_skinning_transform(uuid)", false),
        ("game_dawnport_items_retire(uuid)", false),
        ("game_house_bed_sleep_receipted(uuid,numeric)", false),
        ("game_house_tile_items(uuid,text,bytea)", false),
        ("game_house_timed_item_due(uuid,text)", false),
        ("game_item_house_placement(uuid)", false),
        ("game_node_registration_ended(uuid,numeric)", false),
        (
            "game_platform_enforcement_configuration_read_locked()",
            false,
        ),
        ("game_player_death_container_slot_remove(uuid)", false),
        (
            "game_store_restore_conflict_record(uuid,numeric,uuid)",
            true,
        ),
    ] {
        let executes: (bool, bool, bool) = sqlx::query_as(
            "SELECT has_function_privilege('oteryn_game_runtime',p.oid,'EXECUTE'),
                    has_function_privilege('oteryn_game_control',p.oid,'EXECUTE'),
                    EXISTS(SELECT 1 FROM aclexplode(p.proacl) a
                           WHERE a.grantee=0 AND a.privilege_type='EXECUTE')
             FROM pg_proc p WHERE p.oid=$1::regprocedure",
        )
        .bind(signature)
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(executes, (true, control, false), "{signature}");
    }
    Ok(())
}

async fn exercise_bed_receipt_read(h: &Harness) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL ROLE oteryn_game_runtime")
        .execute(&mut *tx)
        .await?;
    let direct = sqlx::query("SELECT 1 FROM game_house_bed_sleep_receipts LIMIT 1")
        .fetch_optional(&mut *tx)
        .await;
    let state = direct
        .as_ref()
        .err()
        .and_then(sqlx::Error::as_database_error)
        .and_then(sqlx::error::DatabaseError::code)
        .map(|code| code.into_owned());
    assert_eq!(state.as_deref(), Some("42501"), "{direct:?}");
    tx.rollback().await?;

    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL ROLE oteryn_game_runtime")
        .execute(&mut *tx)
        .await?;
    let replayed: bool =
        sqlx::query_scalar("SELECT game_house_bed_sleep_receipted(encode($1,'hex')::uuid,1)")
            .bind(id(fixture::SESSION).as_slice())
            .fetch_one(&mut *tx)
            .await?;
    assert!(!replayed, "an unknown session has no bed-sleep receipt");
    tx.rollback().await?;
    println!("runtime gameplay grants: assertions reached");
    Ok(())
}
