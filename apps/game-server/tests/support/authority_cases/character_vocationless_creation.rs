//! Create version 3 and bootstrap version 5 under the per-World policy of migration 5239.
use super::*;
use durability::character_authority::creation_policy::{VocationAtCreation, WorldCreationPolicy};
use native_admission_source::character_commands::{CREATE_COMMAND, Decision, Input};
use oteryn_game_server::character_bootstrap_intent::{
    BootstrapVersion, decode_producer_response_version,
};

const SOURCE: &str = "oteryn:character-authority:primary";
const MISMATCH: &str = "CHAR_CMD_VOCATION_MODE_MISMATCH";
const WORLD: u8 = 90;
const ACCOUNT: u8 = 41;

#[test]
fn world_policy_decides_whether_creation_states_a_vocation_postgres() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            (|| -> TestResult {
                tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()?
                    .block_on(async {
                        let db = Database::create(admin, "vocationless_creation").await?;
                        let result = exercise(&db).await;
                        db.cleanup().await?;
                        result
                    })
            })()
            .map_err(|e| e.to_string())
        })?
        .join()
        .map_err(|_| "vocationless creation worker panicked")?
        .map_err(Into::into)
}

/// The version 3 create body: version 2 without its vocation.
fn vocationless_create(operation: u8, revision: u64, now: i64) -> String {
    create(operation, revision, now)
        .replace(r#""contract_version":2"#, r#""contract_version":3"#)
        .replace(r#""requested_vocation":"Knight","#, "")
}

fn create(operation: u8, revision: u64, now: i64) -> String {
    create_intent(
        operation,
        ACCOUNT,
        WORLD,
        revision,
        &name_for(operation),
        (now - 1, now + 120),
    )
}

fn bootstrap(
    operation: u8,
    revision: i64,
    version: BootstrapVersion,
) -> TestResult<CharacterBootstrapIntentV1> {
    let mut raw = Wire::new(operation, ACCOUNT, revision)?
        .json()
        .replace("starter-1", "newhaven-starter-r1");
    if version == BootstrapVersion::WithoutVocation {
        raw = raw
            .replace(r#""contract_version":4"#, r#""contract_version":5"#)
            .replace(r#""requested_vocation":"Knight","#, "");
    }
    decode_producer_response_version(raw.as_bytes(), id(operation), version)
        .map_err(|e| format!("{e:?}").into())
}

async fn exercise(db: &Database) -> TestResult {
    use BootstrapVersion::{WithVocation, WithoutVocation};
    use VocationAtCreation::{Forbidden, Required};
    let root = DurabilityRoot::connect_test_runtime(&db.url)?;
    assert!(root.maintain_ready_once().await?);
    let pool = sqlx::PgPool::connect(&db.url).await?;
    let retained = fence_parent().join(format!("oteryn-vocationless-{}", db.name));
    std::fs::create_dir(&retained)?;
    let recovery = CharacterRecoveryStore::open(&retained, "character-primary", "game-ops")
        .map_err(|e| format!("{e:?}"))?;
    let fresh = recovery
        .authorize_fresh_store(id(11), 100)
        .map_err(|e| format!("{e:?}"))?;
    root.admit_fresh_character_recovery(&fresh)
        .await
        .map_err(|e| format!("{e:?}"))?;
    drop(fresh);
    let sealed = recovery.seal_current().map_err(|e| format!("{e:?}"))?;
    let authority = root
        .open_character_authority(&sealed)
        .await
        .map_err(|e| format!("{e:?}"))?;
    let node = register(&root, 1, None).await?;
    initialize_s2(&root, &node).await?;
    let world = WorldId::from_bytes(id(WORLD)).map_err(|e| format!("{e:?}"))?;

    // The first Channel assignment brings the World's REQUIRED row; a second Channel changes nothing.
    assert!(matches!(
        root.set_world_creation_policy(world, Required).await,
        Err(CharacterAuthorityError::Rejected)
    ));
    assign_world(&pool, &root, &node, WORLD, 95).await?;
    let policy = |vocation_at_creation, policy_revision| {
        vec![WorldCreationPolicy {
            world_id: world,
            vocation_at_creation,
            policy_revision,
        }]
    };
    let policies = async || {
        root.world_creation_policies()
            .await
            .map_err(|e| format!("{e:?}"))
    };
    assert_eq!(policies().await?, policy(Required, 1));
    assign_world(&pool, &root, &node, WORLD, 96).await?;
    assert_eq!(policies().await?, policy(Required, 1));

    // Without the Newhaven starter nobody could make the choice in the game.
    configure(&pool, ["profile-1", "ruleset-1", "content-1", "starter-1"]).await?;
    assert!(matches!(
        root.set_world_creation_policy(world, Forbidden).await,
        Err(CharacterAuthorityError::Rejected)
    ));
    configure(
        &pool,
        ["profile-1", "ruleset-1", "content-1", "newhaven-starter-r1"],
    )
    .await?;
    allow(&root, &node, ACCOUNT).await?;
    let now = now_secs()?;
    let decide = async |operation: u8, raw: &str| {
        root.decide_character_command(
            &authority,
            &node,
            SOURCE,
            CREATE_COMMAND,
            &uuid(id(operation)),
            Input::Intent(raw.as_bytes()),
        )
        .await
    };
    let code = |decision: &Decision| match decision {
        Decision::Publish { result_code, .. } => result_code.clone(),
        other => format!("{other:?}"),
    };

    // REQUIRED refuses both forms without a vocation, finally and without a trace.
    let refused = vocationless_create(61, 5, now);
    let refusal = decide(61, &refused).await;
    assert_eq!(code(&refusal), MISMATCH);
    assert!(matches!(
        root.bootstrap_character(&authority, &node, &bootstrap(71, 1, WithoutVocation)?)
            .await,
        Err(CharacterAuthorityError::Rejected)
    ));
    assert_eq!(roots(&pool).await?, 0);

    let set = async |value| {
        root.set_world_creation_policy(world, value)
            .await
            .map_err(|e| format!("{e:?}"))
    };
    assert_eq!(set(Forbidden).await?, 2);
    assert_eq!(set(Forbidden).await?, 2);
    // The starter cannot leave Newhaven while a World depends on it.
    assert!(
        configure(&pool, ["profile-1", "ruleset-1", "content-1", "starter-1"])
            .await
            .is_err()
    );
    // The stored refusal is republished as it was; the policy never re-decides an operation.
    assert_eq!(decide(61, &refused).await, refusal);

    // FORBIDDEN takes them, and refuses the forms with a vocation.
    let raw = vocationless_create(62, 6, now);
    let created = decide(62, &raw).await;
    assert_eq!(code(&created), "CHAR_CMD_OK");
    assert_eq!(decide(62, &raw).await, created);
    assert_eq!(decide(62, &create(62, 6, now)).await, Decision::Conflict);
    let Decision::Publish { receipt, .. } = &created else {
        return Err("create without a vocation was not published".into());
    };
    let receipt: serde_json::Value = serde_json::from_slice(receipt)?;
    let character = receipt["character_id"]
        .as_str()
        .ok_or("missing character")?;
    assert_unchosen(&pool, character).await?;
    let created_id = durability::character_authority::uuid_text(character)?;
    assert!(root.vocation_choice_pending(created_id, id(WORLD)).await?);
    assert_eq!(code(&decide(63, &create(63, 7, now)).await), MISMATCH);

    let intent = bootstrap(72, 2, WithoutVocation)?;
    let record = root
        .bootstrap_character(&authority, &node, &intent)
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_unchosen(&pool, &uuid(*record.character_id.as_bytes())).await?;
    assert_eq!(
        root.bootstrap_character(&authority, &node, &intent)
            .await
            .map_err(|e| format!("{e:?}"))?,
        record
    );
    assert!(matches!(
        root.bootstrap_character(&authority, &node, &bootstrap(73, 3, WithVocation)?)
            .await,
        Err(CharacterAuthorityError::Rejected)
    ));

    // The receipt keeps the contract version, because the binding layout is the retired version 3's.
    let stored: Vec<Option<i16>> =
        sqlx::query_scalar("SELECT intent_contract_version FROM game_character_operation_receipts")
            .fetch_all(&pool)
            .await?;
    assert_eq!(stored, [Some(5)]);
    assert_eq!(
        root.reconcile_character_bootstrap_version(&authority, id(72), WithoutVocation)
            .await
            .map_err(|e| format!("{e:?}"))?,
        Some(record.clone())
    );
    assert!(matches!(
        root.reconcile_character_bootstrap(&authority, id(72)).await,
        Err(CharacterAuthorityError::Conflict)
    ));
    let mut legacy = pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *legacy)
        .await?;
    sqlx::query("UPDATE game_character_operation_receipts SET intent_contract_version=NULL")
        .execute(&mut *legacy)
        .await?;
    legacy.commit().await?;
    assert!(matches!(
        root.bootstrap_character(&authority, &node, &intent).await,
        Err(CharacterAuthorityError::Conflict)
    ));

    // No sale before the choice.
    sqlx::query("UPDATE game_bazaar_configuration SET enabled=true,policy=policy||$1::jsonb WHERE singleton")
        .bind(serde_json::json!({
            "obligations_revision": 1, "cooldown_seconds": 0, "snapshot_survives_transfer": true,
            "escrow_account_id": uuid(id(33)), "escrow_capacity": 64, "common_restore_scope": true,
            "proof_retention_seconds": 7_776_000, "v2_receipt_bytes": 270_336
        }))
        .execute(&pool)
        .await?;
    let lock = format!(
        r#"{{"contract_version":2,"command":"LockBazaarCharacter","variant":"PLATFORM_BAZAAR","issuer_authority":"OTERYN_PLATFORM_BAZAAR_AUTHORITY","issuer_decision_id":"{}","source_revision":"70","operation_id":"{}","listing_id":"{}","seller_account_id":"{}","world_id":"{}","character_id":"{character}","expected_character_revision":"1","eligibility_revision":"1","snapshot_schema_version":1,"issued_at_source":"{}","expires_at_source":"{}","audience":"OTERYN_GAME_BAZAAR_AUTHORITY"}}"#,
        uuid(id(200)),
        uuid(id(70)),
        uuid(id(201)),
        uuid(id(ACCOUNT)),
        uuid(id(WORLD)),
        now - 1,
        now + 120
    );
    let locked = root
        .decide_bazaar_command(
            &authority,
            &node,
            SOURCE,
            "LockBazaarCharacter",
            &uuid(id(70)),
            lock.as_bytes(),
        )
        .await;
    assert_eq!(code(&locked), "CHAR_CMD_CHARACTER_NOT_TRANSFERABLE");

    // No move before the choice either. The command itself is closed for every character;
    // `admin_placement_world_refuses_a_character_without_a_vocation` covers the open route.
    let transfer = format!(
        r#"{{"contract_version":2,"command":"TransferCharacterWorld","variant":"PLATFORM_USER_WORLD_TRANSFER","issuer_authority":"OTERYN_PLATFORM_CHARACTER_AUTHORITY","issuer_decision_id":"{}","source_revision":"71","operation_id":"{}","character_id":"{character}","account_id":"{}","expected_character_revision":"1","expected_from_world_id":"{}","target_world_id":"{}","issued_at_source":"{}","expires_at_source":"{}","audience":"OTERYN_GAME_CHARACTER_AUTHORITY"}}"#,
        uuid(id(202)),
        uuid(id(75)),
        uuid(id(ACCOUNT)),
        uuid(id(WORLD)),
        uuid(id(91)),
        now - 1,
        now + 120
    );
    let moved = root
        .decide_character_service(
            &authority,
            &node,
            SOURCE,
            ("TransferCharacterWorld", &uuid(id(75)), 71),
            Input::Intent(transfer.as_bytes()),
        )
        .await;
    assert_eq!(code(&moved), "CHAR_CMD_UNSUPPORTED");
    assert_unchosen(&pool, character).await?;

    // Platform held a later revision, as after a Game restore: the value stays.
    let raise = async |held| {
        root.raise_world_creation_policy(world, held)
            .await
            .map_err(|e| format!("{e:?}"))
    };
    assert_eq!(raise(7).await?, 8);
    assert_eq!(raise(7).await?, 8);
    assert_eq!(policies().await?, policy(Forbidden, 8));

    // The startup integrity check takes the roots without a vocation.
    drop(authority);
    let authority = root
        .open_character_authority(&sealed)
        .await
        .map_err(|e| format!("recovery failed: {e:?}"))?;

    // Back to REQUIRED; a World whose row is missing is a fault, not a default.
    assert_eq!(set(Required).await?, 9);
    // The policy alone decides whether an old client may enter with this Character.
    assert!(!root.vocation_choice_pending(created_id, id(WORLD)).await?);
    let mut fault = pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *fault)
        .await?;
    sqlx::query("DELETE FROM game_world_creation_policies")
        .execute(&mut *fault)
        .await?;
    fault.commit().await?;
    let undecided = root
        .decide_character_command(
            &authority,
            &node,
            SOURCE,
            CREATE_COMMAND,
            &uuid(id(64)),
            Input::Intent(create(64, 8, now).as_bytes()),
        )
        .await;
    assert_eq!(undecided, Decision::Transient);
    assert!(matches!(
        root.bootstrap_character(&authority, &node, &bootstrap(74, 4, WithVocation)?)
            .await,
        Err(CharacterAuthorityError::Unavailable(_))
    ));
    assert_eq!(roots(&pool).await?, 2);

    pool.close().await;
    drop(authority);
    drop(root);
    std::fs::remove_dir_all(retained)?;
    Ok(())
}

async fn roots(pool: &sqlx::PgPool) -> TestResult<i64> {
    count(pool, "SELECT count(*) FROM game_character_roots").await
}

/// The root records no creation vocation and has no build row, so the present vocation is `none`.
async fn assert_unchosen(pool: &sqlx::PgPool, character: &str) -> TestResult {
    let row: (Option<String>, String, bool) = sqlx::query_as(
        "SELECT r.creation_vocation, r.starter_template_revision, EXISTS (SELECT 1 FROM game_character_build_state b WHERE b.character_id=r.character_id) FROM game_character_roots r WHERE r.character_id=$1::text::uuid",
    )
    .bind(character)
    .fetch_one(pool)
    .await?;
    assert_eq!(row, (None, "newhaven-starter-r1".into(), false));
    Ok(())
}
