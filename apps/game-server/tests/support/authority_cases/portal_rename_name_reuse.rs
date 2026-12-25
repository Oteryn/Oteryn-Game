use super::character_services_node_replay::historical_portal_rename;
use super::{
    CharacterAuthorityError, CharacterRecoveryStore, Database, DurabilityRoot, TestResult, Wire,
    allow, assign_world, configure, fence_parent, id, initialize_s2, register, uuid,
};
use crate::native_admission_source::character_commands::{Decision, Input};
use oteryn_gameplay_durability::durability::character_services::RELEASED_NAME_HOLD_SECONDS;

#[test]
fn portal_rename_replay_preserves_name_ownership_after_the_global_hold_expires() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    std::thread::Builder::new()
        .name("portal-rename-name-reuse".into())
        .stack_size(64 << 20)
        .spawn(move || {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|error| error.to_string())?
                .block_on(async {
                    tokio::time::timeout(std::time::Duration::from_secs(180), async {
                        let database = Database::create(admin, "rename_hold").await?;
                        let outcome = name_reuse(&database).await;
                        let cleanup = database.cleanup().await;
                        outcome?;
                        cleanup
                    })
                    .await
                    .map_err(|_| "portal rename PostgreSQL case exceeded its deadline")?
                })
                .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "portal rename PostgreSQL thread panicked")?
        .map_err(Into::into)
}

async fn name_reuse(database: &Database) -> TestResult {
    let root = DurabilityRoot::connect_test_runtime(&database.url)?;
    assert!(root.maintain_ready_once().await?);
    let pool = sqlx::PgPool::connect(&database.url).await?;
    let retained = tempfile::tempdir_in(fence_parent())?;
    let recovery = CharacterRecoveryStore::open(retained.path(), "character-primary", "game-ops")
        .map_err(|e| format!("{e:?}"))?;
    {
        let fresh = recovery
            .authorize_fresh_store(id(11), 100)
            .map_err(|e| format!("{e:?}"))?;
        root.admit_fresh_character_recovery(&fresh)
            .await
            .map_err(|e| format!("{e:?}"))?;
    }
    let fence = recovery.seal_current().map_err(|e| format!("{e:?}"))?;
    let authority = root
        .open_character_authority(&fence)
        .await
        .map_err(|e| format!("{e:?}"))?;
    let node = register(&root, 1, None).await?;
    initialize_s2(&root, &node).await?;
    assign_world(&pool, &root, &node, 90, 95).await?;
    assign_world(&pool, &root, &node, 91, 96).await?;
    configure(&pool, ["profile-1", "ruleset-1", "content-1", "starter-1"]).await?;
    allow(&root, &node, 31).await?;
    allow(&root, &node, 32).await?;

    let mut original = Wire::new(21, 31, 1)?;
    original.name = "Aldric Vale".into();
    let original = root
        .bootstrap_character(&authority, &node, &original.decode()?)
        .await
        .map_err(|e| format!("{e:?}"))?;
    let character = uuid(*original.character_id.as_bytes());
    let account = uuid(*original.account_id.as_bytes());
    sqlx::query(
        "INSERT INTO game_character_progression_state
         SELECT character_id,1,50,1000,profile_revision,ruleset_revision,content_revision,
           'simulation-1','evidence-1','declaration-1','policy-1','reward-1'
         FROM game_character_roots WHERE character_id=$1::uuid",
    )
    .bind(&character)
    .execute(&pool)
    .await?;

    let mut claimant = Wire::new(22, 32, 2)?;
    claimant.world = 91;
    claimant.name = "ALDRICVALE".into();
    let claimant_intent = claimant.decode()?;
    assert!(matches!(
        root.bootstrap_character(&authority, &node, &claimant_intent)
            .await,
        Err(CharacterAuthorityError::NameUnavailable)
    ));

    let now: i64 = sqlx::query_scalar("SELECT game_account_closure_now()")
        .fetch_one(&pool)
        .await?;
    sqlx::raw_sql(
        "CREATE TABLE rename_hold_clock(value bigint NOT NULL);
         GRANT SELECT ON rename_hold_clock TO oteryn_game_runtime;
         CREATE OR REPLACE FUNCTION game_character_service_now() RETURNS bigint
           LANGUAGE sql STABLE SET search_path=pg_catalog,public
           AS 'SELECT value FROM rename_hold_clock';
         CREATE OR REPLACE FUNCTION game_character_service_projection_now() RETURNS bigint
           LANGUAGE sql STABLE SET search_path=pg_catalog,public
           AS 'SELECT value FROM rename_hold_clock';",
    )
    .execute(&pool)
    .await?;
    sqlx::query("INSERT INTO rename_hold_clock VALUES($1)")
        .bind(now)
        .execute(&pool)
        .await?;

    // A pre-activation-gate commit can survive and be requested again by Platform.
    let operation = uuid(id(201));
    let raw = format!(
        r#"{{"contract_version":2,"command":"RenameCharacter","variant":"PLATFORM_USER_RENAME","issuer_authority":"OTERYN_PLATFORM_CHARACTER_AUTHORITY","issuer_decision_id":"{}","source_revision":"1","operation_id":"{operation}","character_id":"{character}","account_id":"{account}","expected_character_revision":"1","requested_name":"Redwood Vale","issued_at_source":"{now}","expires_at_source":"{}","audience":"OTERYN_GAME_CHARACTER_AUTHORITY"}}"#,
        uuid(id(202)),
        now + 300,
    );
    let receipt = historical_portal_rename::seed(&pool, raw.as_bytes(), now).await?;
    let (key, released, available): (String, i64, i64) = sqlx::query_as(
        "SELECT name_key,released_at,available_at FROM game_character_service_name_holds
         WHERE character_id=$1::uuid",
    )
    .bind(&character)
    .fetch_one(&pool)
    .await?;
    assert_eq!(key, "aldricvale");
    assert_eq!(released, now);
    assert_eq!(available, now + RELEASED_NAME_HOLD_SECONDS);

    sqlx::query("UPDATE rename_hold_clock SET value=$1")
        .bind(available - 1)
        .execute(&pool)
        .await?;
    assert!(matches!(
        root.bootstrap_character(&authority, &node, &claimant_intent)
            .await,
        Err(CharacterAuthorityError::NameUnavailable)
    ));
    sqlx::query("UPDATE rename_hold_clock SET value=$1")
        .bind(available)
        .execute(&pool)
        .await?;
    let claimed = root
        .bootstrap_character(&authority, &node, &claimant_intent)
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_ne!(claimed.world_id, original.world_id);

    let entry = ("RenameCharacter", operation.as_str(), 1);
    let source = "oteryn:character-authority:primary";
    assert_eq!(
        root.decide_character_service(
            &authority,
            &node,
            source,
            entry,
            Input::Intent(raw.as_bytes())
        )
        .await,
        Decision::Publish {
            receipt,
            result_code: "CHAR_CMD_OK".into()
        }
    );
    let changed = raw.replace("Redwood Vale", "Another Name");
    assert_eq!(
        root.decide_character_service(
            &authority,
            &node,
            source,
            entry,
            Input::Intent(changed.as_bytes())
        )
        .await,
        Decision::Conflict
    );
    let claimant_id: String = sqlx::query_scalar(
        "SELECT character_id::text FROM game_character_name_reservations WHERE name_key=$1",
    )
    .bind(&key)
    .fetch_one(&pool)
    .await?;
    assert_eq!(claimant_id, uuid(*claimed.character_id.as_bytes()));
    let original_state: (String, String, i64, bool) = sqlx::query_as(
        "SELECT r.name,r.character_revision::text,
                (SELECT count(*) FROM game_character_service_changes WHERE character_id=r.character_id),
                EXISTS(SELECT 1 FROM game_character_service_name_holds WHERE name_key=$2)
         FROM game_character_roots r WHERE r.character_id=$1::uuid",
    )
    .bind(&character)
    .bind(&key)
    .fetch_one(&pool)
    .await?;
    assert_eq!(
        original_state,
        ("Redwood Vale".into(), "2".into(), 1, false)
    );

    // A rename committed before naming policy revision 2 keeps its answer, and
    // the Character that holds the refused name still loads.
    let operation = uuid(id(203));
    let refused_today = raw
        .replace(&uuid(id(201)), &operation)
        .replace(&uuid(id(202)), &uuid(id(204)))
        .replace("\"source_revision\":\"1\"", "\"source_revision\":\"2\"")
        .replace(
            "\"expected_character_revision\":\"1\"",
            "\"expected_character_revision\":\"2\"",
        )
        .replace("Redwood Vale", "Gamemaster");
    let receipt =
        historical_portal_rename::seed(&pool, refused_today.as_bytes(), available).await?;
    assert_eq!(
        root.decide_character_service(
            &authority,
            &node,
            source,
            ("RenameCharacter", operation.as_str(), 2),
            Input::Intent(refused_today.as_bytes())
        )
        .await,
        Decision::Publish {
            receipt,
            result_code: "CHAR_CMD_OK".into()
        }
    );
    drop(authority);
    let authority = root
        .open_character_authority(&fence)
        .await
        .map_err(|e| format!("{e:?}"))?;
    let loaded = root
        .read_character_chat_name(&authority, original.character_id)
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(
        loaded.as_ref().map(|name| name.as_str()),
        Some("Gamemaster")
    );
    eprintln!("PG_ASSERT portal_rename_replay_preserves_name_ownership_after_hold_expiry ok");
    Ok(())
}
