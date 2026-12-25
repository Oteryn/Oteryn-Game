//! The actual node decider must recover immutable receipts before fresh eligibility.
use super::*;
use native_admission_source::character_commands::{Decision, Input};

#[path = "../historical_portal_rename.rs"]
pub(super) mod historical_portal_rename;

#[test]
fn character_services_v2_node_replays_receipt_when_security_peer_is_down() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    let (send, receive) = std::sync::mpsc::sync_channel(1);
    let stage = std::sync::Arc::new(std::sync::Mutex::new("fixture"));
    let observed = stage.clone();
    std::thread::Builder::new()
        .name("service-node-replay".into())
        .stack_size(64 << 20)
        .spawn(move || {
            let result = (|| -> TestResult {
                tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()?
                    .block_on(async move {
                        let database = Database::create(admin, "service_node_replay").await?;
                        let result = node_replay(&database, &stage).await;
                        let cleanup = database.cleanup().await;
                        result?;
                        cleanup
                    })
            })()
            .map_err(|error| error.to_string());
            let _ = send.send(result);
        })?;
    receive
        .recv_timeout(std::time::Duration::from_secs(120))
        .map_err(|error| {
            format!(
                "node replay watchdog at {}: {error}",
                observed.lock().map(|v| *v).unwrap_or("stage lock")
            )
        })?
        .map_err(Into::into)
}
async fn node_replay(database: &Database, stage: &std::sync::Mutex<&'static str>) -> TestResult {
    let root = DurabilityRoot::connect_test_runtime(&database.url)?;
    assert!(root.maintain_ready_once().await?);
    let pool = sqlx::PgPool::connect(&database.url).await?;
    let retained = fence_parent().join(format!("service-node-replay-{}", database.name));
    std::fs::create_dir(&retained)?;
    let recovery = CharacterRecoveryStore::open(&retained, "character-primary", "game-ops")
        .map_err(|e| format!("{e:?}"))?;
    *stage.lock().map_err(|_| "stage")? = "fresh recovery admission";
    let fresh = recovery
        .authorize_fresh_store(id(11), 100)
        .map_err(|e| format!("{e:?}"))?;
    root.admit_fresh_character_recovery(&fresh)
        .await
        .map_err(|e| format!("{e:?}"))?;
    drop(fresh);
    *stage.lock().map_err(|_| "stage")? = "recovery seal";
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
    sqlx::query("INSERT INTO game_character_progression_state SELECT character_id,1,50,1000,profile_revision,ruleset_revision,content_revision,'simulation-1','evidence-1','declaration-1','policy-1','reward-1' FROM game_character_roots WHERE character_id=$1::uuid").bind(&character).execute(&pool).await?;
    let now: i64 = sqlx::query_scalar("SELECT game_account_closure_now()")
        .fetch_one(&pool)
        .await?;
    sqlx::query("CREATE TABLE service_node_clock(value bigint NOT NULL)")
        .execute(&pool)
        .await?;
    sqlx::query("INSERT INTO service_node_clock VALUES($1)")
        .bind(now)
        .execute(&pool)
        .await?;
    sqlx::query("GRANT SELECT ON service_node_clock TO oteryn_game_runtime")
        .execute(&pool)
        .await?;
    sqlx::query("CREATE OR REPLACE FUNCTION game_character_service_now() RETURNS bigint LANGUAGE sql STABLE SET search_path=pg_catalog,public AS 'SELECT value FROM service_node_clock'").execute(&pool).await?;
    sqlx::query("CREATE OR REPLACE FUNCTION game_character_service_projection_now() RETURNS bigint LANGUAGE sql STABLE SET search_path=pg_catalog,public AS 'SELECT value FROM service_node_clock'").execute(&pool).await?;
    *stage.lock().map_err(|_| "stage")? = "fresh portal rename without a purchase binding";
    let unbound_operation = uuid(id(240));
    let unbound_raw = format!(
        r#"{{"contract_version":2,"command":"RenameCharacter","variant":"PLATFORM_USER_RENAME","issuer_authority":"OTERYN_PLATFORM_CHARACTER_AUTHORITY","issuer_decision_id":"{}","source_revision":"20","operation_id":"{}","character_id":"{}","account_id":"{}","expected_character_revision":"1","requested_name":"Redwood View","issued_at_source":"{}","expires_at_source":"{}","audience":"OTERYN_GAME_CHARACTER_AUTHORITY"}}"#,
        uuid(id(241)),
        unbound_operation,
        character,
        account,
        now,
        now + 300,
    );
    let unbound = root
        .decide_character_service(
            &authority,
            &node,
            "oteryn:character-authority:primary",
            ("RenameCharacter", &unbound_operation, 20),
            Input::Intent(unbound_raw.as_bytes()),
        )
        .await;
    assert!(
        matches!(unbound, Decision::Publish { ref result_code, .. } if result_code == "CHAR_CMD_UNSUPPORTED"),
        "fresh unbound rename must be refused: {unbound:?}"
    );
    let changes: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_character_service_changes WHERE character_id=$1::uuid",
    )
    .bind(&character)
    .fetch_one(&pool)
    .await?;
    assert_eq!(changes, 0);
    eprintln!("PG_ASSERT character_services_v2_unbound_rename_refused ok");

    let operation = uuid(id(201));
    let raw=format!(r#"{{"contract_version":2,"command":"RenameCharacter","variant":"PLATFORM_USER_RENAME","issuer_authority":"OTERYN_PLATFORM_CHARACTER_AUTHORITY","issuer_decision_id":"{}","source_revision":"1","operation_id":"{}","character_id":"{}","account_id":"{}","expected_character_revision":"1","requested_name":"Redwood Vale","issued_at_source":"{}","expires_at_source":"{}","audience":"OTERYN_GAME_CHARACTER_AUTHORITY"}}"#,uuid(id(202)),operation,character,account,now,now+300).into_bytes();
    let stored = Decision::Publish {
        receipt: historical_portal_rename::seed(&pool, &raw, now).await?,
        result_code: "CHAR_CMD_OK".into(),
    };
    *stage.lock().map_err(|_| "stage")? = "unavailable security peer";
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let port = listener.local_addr()?.port();
    drop(listener);
    let ca = rcgen::generate_simple_self_signed(vec!["source.test".into()])?;
    let descriptor = native_admission_source::descriptor::ProducerDescriptor::new(
        "platform".into(),
        ("127.0.0.1".into(), port),
        "source.test".into(),
        "source.test".into(),
        vec![ca.cert.der().clone()],
        vec![rustls::pki_types::CertificateDer::from(
            include_bytes!("../spell-save-tls-fixture/client.der").to_vec(),
        )],
        rustls::pki_types::PrivateKeyDer::try_from(
            include_bytes!("../spell-save-tls-fixture/client-key.der").to_vec(),
        )?,
    )
    .map_err(|e| format!("{e:?}"))?;
    let evidence = gameplay_transport::fresh_evidence::FreshEvidenceSource::new(descriptor);
    assert!(
        evidence
            .refresh_account(&root, &node, &account)
            .await
            .is_err()
    );
    *stage.lock().map_err(|_| "stage")? = "production node receipt recovery";
    let replay = production_server::node::serve::decide_character_service_for_node(
        &root,
        &authority,
        &node,
        &evidence,
        "oteryn:character-authority:primary",
        ("RenameCharacter", &operation, 1),
        Input::Intent(&raw),
    )
    .await;
    assert_eq!(
        replay, stored,
        "stored receipt must not depend on fresh security availability"
    );
    assert_eq!(
        production_server::node::serve::decide_character_service_for_node(
            &root,
            &authority,
            &node,
            &evidence,
            "oteryn:character-authority:primary",
            ("RenameCharacter", &operation, 2),
            Input::Intent(&raw),
        )
        .await,
        Decision::Conflict,
        "stored bytes must not override a contradictory listed revision"
    );

    let oversized_operation = uuid(id(236));
    let oversized_marker = oteryn_gameplay_durability::durability::character_command::oversized_binding(
        "RenameCharacter",
    );
    sqlx::query("INSERT INTO game_character_service_receipts(operation_id,command,variant,source_revision,intent,receipt,result_code,recovery_generation,decided_at) VALUES($1::uuid,'RenameCharacter','PLATFORM_USER_RENAME',17,$2,'historical oversized refusal','CHAR_CMD_INTENT_INVALID',1,$3)")
        .bind(&oversized_operation).bind(oversized_marker).bind(now).execute(&pool).await?;
    assert_eq!(
        production_server::node::serve::decide_character_service_for_node(
            &root,
            &authority,
            &node,
            &evidence,
            "oteryn:character-authority:primary",
            ("RenameCharacter", &oversized_operation, 17),
            Input::Oversized,
        )
        .await,
        Decision::Conflict,
        "an opaque read must not replay a historical oversized refusal"
    );
    eprintln!("PG_ASSERT character_services_node_replay_bindings ok");

    *stage.lock().map_err(|_| "stage")? = "activation gate";
    assign_world(&pool, &root, &node, 91, 96).await?;
    let before_disabled: (String, i16, String) = sqlx::query_as(
        "SELECT world_id::text,sex,character_revision::text FROM game_character_roots WHERE character_id=$1::uuid",
    )
    .bind(&character)
    .fetch_one(&pool)
    .await?;
    let fresh_rename_operation = uuid(id(239));
    let fresh_rename = std::str::from_utf8(&raw)?
        .replace(&operation, &fresh_rename_operation)
        .replace(&uuid(id(202)), &uuid(id(242)))
        .replace("\"source_revision\":\"1\"", "\"source_revision\":\"19\"")
        .replace("\"expected_character_revision\":\"1\"", "\"expected_character_revision\":\"2\"")
        .replace("Redwood Vale", "Redwood View");
    let fresh_rename = production_server::node::serve::decide_character_service_for_node(
        &root,
        &authority,
        &node,
        &evidence,
        "oteryn:character-authority:primary",
        ("RenameCharacter", &fresh_rename_operation, 19),
        Input::Intent(fresh_rename.as_bytes()),
    )
    .await;
    assert!(
        matches!(fresh_rename, Decision::Publish { ref result_code, .. } if result_code == "CHAR_CMD_UNSUPPORTED"),
        "fresh portal rename must be gated: {fresh_rename:?}"
    );

    let world_operation = uuid(id(203));
    let world_raw=format!(r#"{{"contract_version":2,"command":"TransferCharacterWorld","variant":"PLATFORM_USER_WORLD_TRANSFER","issuer_authority":"OTERYN_PLATFORM_CHARACTER_AUTHORITY","issuer_decision_id":"{}","source_revision":"2","operation_id":"{}","character_id":"{}","account_id":"{}","expected_character_revision":"2","expected_from_world_id":"{}","target_world_id":"{}","issued_at_source":"{}","expires_at_source":"{}","audience":"OTERYN_GAME_CHARACTER_AUTHORITY"}}"#,uuid(id(204)),world_operation,character,account,uuid(id(90)),uuid(id(91)),now,now+300).into_bytes();
    let world = production_server::node::serve::decide_character_service_for_node(
        &root,
        &authority,
        &node,
        &evidence,
        "oteryn:character-authority:primary",
        ("TransferCharacterWorld", &world_operation, 2),
        Input::Intent(&world_raw),
    )
    .await;
    assert!(
        matches!(world,Decision::Publish{ref result_code,..} if result_code=="CHAR_CMD_UNSUPPORTED"),
        "fresh world transfer must be gated: {world:?}"
    );
    let sex_operation = uuid(id(205));
    let sex_raw=format!(r#"{{"contract_version":2,"command":"ChangeCharacterSex","variant":"PLATFORM_USER_SEX_CHANGE","issuer_authority":"OTERYN_PLATFORM_CHARACTER_AUTHORITY","issuer_decision_id":"{}","source_revision":"3","operation_id":"{}","character_id":"{}","account_id":"{}","expected_character_revision":"2","requested_sex":2,"issued_at_source":"{}","expires_at_source":"{}","audience":"OTERYN_GAME_CHARACTER_AUTHORITY"}}"#,uuid(id(206)),sex_operation,character,account,now,now+300).into_bytes();
    let sex = production_server::node::serve::decide_character_service_for_node(
        &root,
        &authority,
        &node,
        &evidence,
        "oteryn:character-authority:primary",
        ("ChangeCharacterSex", &sex_operation, 3),
        Input::Intent(&sex_raw),
    )
    .await;
    assert!(
        matches!(sex,Decision::Publish{ref result_code,..} if result_code=="CHAR_CMD_UNSUPPORTED"),
        "fresh sex change must be gated: {sex:?}"
    );
    let unchanged:(String,i16,String)=sqlx::query_as("SELECT world_id::text,sex,character_revision::text FROM game_character_roots WHERE character_id=$1::uuid").bind(&character).fetch_one(&pool).await?;
    assert_eq!(
        unchanged, before_disabled,
        "gated commands must not change the character"
    );

    let contradictory_operation = uuid(id(212));
    let contradictory_raw = format!(
        r#"{{"contract_version":2,"command":"RenameCharacter","operation_id":"{}"}}"#,
        contradictory_operation
    )
    .into_bytes();
    let contradictory = root
        .decide_character_service(
            &authority,
            &node,
            "oteryn:character-authority:primary",
            ("ChangeCharacterSex", &contradictory_operation, 7),
            Input::Intent(&contradictory_raw),
        )
        .await;
    assert_eq!(contradictory, Decision::Conflict);
    let contradictory_receipts: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_character_service_receipts WHERE operation_id=$1::uuid",
    )
    .bind(&contradictory_operation)
    .fetch_one(&pool)
    .await?;
    assert_eq!(contradictory_receipts, 0);

    for (duplicate_operation, duplicate_raw) in [
        (
            uuid(id(215)),
            format!(
                r#"{{"command":"ChangeCharacterSex","command":"RenameCharacter","operation_id":"{}"}}"#,
                uuid(id(215))
            ),
        ),
        (
            uuid(id(216)),
            format!(
                r#"{{"command":"RenameCharacter","command":"ChangeCharacterSex","operation_id":"{}"}}"#,
                uuid(id(216))
            ),
        ),
        (
            uuid(id(217)),
            format!(
                r#"{{"command":"ChangeCharacterSex","operation_id":"{}","operation_id":"{}"}}"#,
                uuid(id(218)),
                uuid(id(217))
            ),
        ),
    ] {
        let duplicate = root
            .decide_character_service(
                &authority,
                &node,
                "oteryn:character-authority:primary",
                ("ChangeCharacterSex", &duplicate_operation, 7),
                Input::Intent(duplicate_raw.as_bytes()),
            )
            .await;
        assert_eq!(duplicate, Decision::Conflict);
        let duplicate_receipts: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_character_service_receipts WHERE operation_id=$1::uuid",
        )
        .bind(&duplicate_operation)
        .fetch_one(&pool)
        .await?;
        assert_eq!(duplicate_receipts, 0);
    }

    let occupied_operation = uuid(id(213));
    sqlx::query("INSERT INTO game_character_command_receipts(operation_id,command,command_binding,outcome,result_code,recovery_generation,decided_at,receipt) VALUES($1::uuid,'CreateCharacter',$2,2,'CHAR_CMD_INTENT_INVALID',1,$3,$4)")
        .bind(&occupied_operation)
        .bind(b"occupied by another command profile")
        .bind(now)
        .bind(b"occupied receipt")
        .execute(&pool)
        .await?;
    let occupied_raw=format!(r#"{{"contract_version":2,"command":"ChangeCharacterSex","variant":"PLATFORM_USER_SEX_CHANGE","issuer_authority":"OTERYN_PLATFORM_CHARACTER_AUTHORITY","issuer_decision_id":"{}","source_revision":"6","operation_id":"{}","character_id":"{}","account_id":"{}","expected_character_revision":"2","requested_sex":1,"issued_at_source":"{}","expires_at_source":"{}","audience":"OTERYN_GAME_CHARACTER_AUTHORITY"}}"#,uuid(id(214)),occupied_operation,character,account,now,now+300).into_bytes();
    let occupied = root
        .decide_character_service(
            &authority,
            &node,
            "oteryn:character-authority:primary",
            ("ChangeCharacterSex", &occupied_operation, 6),
            Input::Intent(&occupied_raw),
        )
        .await;
    assert_eq!(occupied, Decision::Conflict);
    let occupied_receipts: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_character_service_receipts WHERE operation_id=$1::uuid",
    )
    .bind(&occupied_operation)
    .fetch_one(&pool)
    .await?;
    assert_eq!(occupied_receipts, 0);

    let before_rejected: (String, i16, String) = sqlx::query_as(
        "SELECT name,sex,character_revision::text FROM game_character_roots WHERE character_id=$1::uuid",
    )
    .bind(&character)
    .fetch_one(&pool)
    .await?;
    for (trailing_operation, listed_command, source_revision) in [
        (uuid(id(219)), "RenameCharacter", 8),
        (uuid(id(221)), "ChangeCharacterSex", 9),
    ] {
        let mut trailing_raw=format!(r#"{{"contract_version":2,"command":"ScheduleCharacterDeletion","variant":"PLATFORM_USER_DELETE","issuer_authority":"OTERYN_PLATFORM_CHARACTER_AUTHORITY","issuer_decision_id":"{}","source_revision":"{}","operation_id":"{}","character_id":"{}","account_id":"{}","expected_character_revision":"2","issued_at_source":"{}","expires_at_source":"{}","audience":"OTERYN_GAME_CHARACTER_AUTHORITY"}}"#,uuid(id(if source_revision == 8 { 220 } else { 222 })),source_revision,trailing_operation,character,account,now,now+300).into_bytes();
        trailing_raw.push(b'x');
        let trailing = root
            .decide_character_service(
                &authority,
                &node,
                "oteryn:character-authority:primary",
                (listed_command, &trailing_operation, source_revision),
                Input::Intent(&trailing_raw),
            )
            .await;
        assert_eq!(trailing, Decision::Conflict);
        let trailing_receipts: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_character_service_receipts WHERE operation_id=$1::uuid",
        )
        .bind(&trailing_operation)
        .fetch_one(&pool)
        .await?;
        assert_eq!(trailing_receipts, 0);
    }

    let oversized_operation = uuid(id(223));
    let oversized = root
        .decide_character_service(
            &authority,
            &node,
            "oteryn:character-authority:primary",
            ("RenameCharacter", &oversized_operation, 10),
            Input::Oversized,
        )
        .await;
    assert_eq!(oversized, Decision::Conflict);
    let oversized_receipts: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_character_service_receipts WHERE operation_id=$1::uuid",
    )
    .bind(&oversized_operation)
    .fetch_one(&pool)
    .await?;
    assert_eq!(oversized_receipts, 0);

    let oversized_intent_operation = uuid(id(224));
    let mut oversized_intent=format!(r#"{{"contract_version":2,"command":"ScheduleCharacterDeletion","variant":"PLATFORM_USER_DELETE","issuer_authority":"OTERYN_PLATFORM_CHARACTER_AUTHORITY","issuer_decision_id":"{}","source_revision":"11","operation_id":"{}","character_id":"{}","account_id":"{}","expected_character_revision":"2","issued_at_source":"{}","expires_at_source":"{}","audience":"OTERYN_GAME_CHARACTER_AUTHORITY"}}"#,uuid(id(225)),oversized_intent_operation,character,account,now,now+300).into_bytes();
    oversized_intent.resize(4097, b'x');
    let oversized_contradiction = root
        .decide_character_service(
            &authority,
            &node,
            "oteryn:character-authority:primary",
            ("RenameCharacter", &oversized_intent_operation, 11),
            Input::Intent(&oversized_intent),
        )
        .await;
    assert_eq!(oversized_contradiction, Decision::Conflict);
    let oversized_intent_receipts: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_character_service_receipts WHERE operation_id=$1::uuid",
    )
    .bind(&oversized_intent_operation)
    .fetch_one(&pool)
    .await?;
    assert_eq!(oversized_intent_receipts, 0);

    let revision_mismatch_operation = uuid(id(226));
    let revision_mismatch_raw=format!(r#"{{"contract_version":2,"command":"RenameCharacter","variant":"PLATFORM_USER_RENAME","issuer_authority":"OTERYN_PLATFORM_CHARACTER_AUTHORITY","issuer_decision_id":"{}","source_revision":"13","operation_id":"{}","character_id":"{}","account_id":"{}","expected_character_revision":"2","requested_name":"Contradictory Vale","issued_at_source":"{}","expires_at_source":"{}","audience":"OTERYN_GAME_CHARACTER_AUTHORITY"}}"#,uuid(id(227)),revision_mismatch_operation,character,account,now,now+300).into_bytes();
    let revision_mismatch = root
        .decide_character_service(
            &authority,
            &node,
            "oteryn:character-authority:primary",
            ("RenameCharacter", &revision_mismatch_operation, 12),
            Input::Intent(&revision_mismatch_raw),
        )
        .await;
    assert_eq!(revision_mismatch, Decision::Conflict);
    let revision_mismatch_receipts: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_character_service_receipts WHERE operation_id=$1::uuid",
    )
    .bind(&revision_mismatch_operation)
    .fetch_one(&pool)
    .await?;
    assert_eq!(revision_mismatch_receipts, 0);
    let after_rejected: (String, i16, String) = sqlx::query_as(
        "SELECT name,sex,character_revision::text FROM game_character_roots WHERE character_id=$1::uuid",
    )
    .bind(&character)
    .fetch_one(&pool)
    .await?;
    assert_eq!(after_rejected, before_rejected);

    let disabled_first_operation = uuid(id(228));
    let disabled_first_raw=format!(r#"{{"contract_version":2,"command":"ChangeCharacterSex","variant":"PLATFORM_USER_SEX_CHANGE","issuer_authority":"OTERYN_PLATFORM_CHARACTER_AUTHORITY","issuer_decision_id":"{}","source_revision":"14","operation_id":"{}","character_id":"{}","account_id":"{}","expected_character_revision":"2","requested_sex":1,"issued_at_source":"{}","expires_at_source":"{}","audience":"OTERYN_GAME_CHARACTER_AUTHORITY"}}"#,uuid(id(229)),disabled_first_operation,character,account,now,now+300).into_bytes();
    let disabled_first = root
        .decide_character_service(
            &authority,
            &node,
            "oteryn:character-authority:primary",
            ("ChangeCharacterSex", &disabled_first_operation, 14),
            Input::Intent(&disabled_first_raw),
        )
        .await;
    assert!(
        matches!(disabled_first,Decision::Publish{ref result_code,..} if result_code=="CHAR_CMD_UNSUPPORTED"),
        "first disabled operation must publish unsupported: {disabled_first:?}"
    );
    let disabled_facts: (String, String) = sqlx::query_as(
        "SELECT variant,source_revision::text FROM game_character_service_receipts WHERE operation_id=$1::uuid AND variant IS NOT NULL AND source_revision IS NOT NULL",
    )
    .bind(&disabled_first_operation)
    .fetch_one(&pool)
    .await?;
    assert_eq!(
        disabled_facts,
        ("PLATFORM_USER_SEX_CHANGE".into(), "14".into())
    );
    let disabled_second_operation = uuid(id(230));
    let disabled_second_raw=format!(r#"{{"contract_version":2,"command":"ChangeCharacterSex","variant":"PLATFORM_USER_SEX_CHANGE","issuer_authority":"OTERYN_PLATFORM_CHARACTER_AUTHORITY","issuer_decision_id":"{}","source_revision":"14","operation_id":"{}","character_id":"{}","account_id":"{}","expected_character_revision":"2","requested_sex":2,"issued_at_source":"{}","expires_at_source":"{}","audience":"OTERYN_GAME_CHARACTER_AUTHORITY"}}"#,uuid(id(231)),disabled_second_operation,character,account,now,now+300).into_bytes();
    let disabled_second = root
        .decide_character_service(
            &authority,
            &node,
            "oteryn:character-authority:primary",
            ("ChangeCharacterSex", &disabled_second_operation, 14),
            Input::Intent(&disabled_second_raw),
        )
        .await;
    assert_eq!(disabled_second, Decision::Conflict);
    let disabled_second_receipts: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_character_service_receipts WHERE operation_id=$1::uuid",
    )
    .bind(&disabled_second_operation)
    .fetch_one(&pool)
    .await?;
    assert_eq!(disabled_second_receipts, 0);

    sqlx::query("UPDATE service_node_clock SET value=$1")
        .bind(now - 1)
        .execute(&pool)
        .await?;
    let rollback_operation = uuid(id(232));
    let rollback_raw=format!(r#"{{"contract_version":2,"command":"RenameCharacter","variant":"PLATFORM_USER_RENAME","issuer_authority":"OTERYN_PLATFORM_CHARACTER_AUTHORITY","issuer_decision_id":"{}","source_revision":"15","operation_id":"{}","character_id":"{}","account_id":"{}","expected_character_revision":"2","requested_name":"123","issued_at_source":"{}","expires_at_source":"{}","audience":"OTERYN_GAME_CHARACTER_AUTHORITY"}}"#,uuid(id(233)),rollback_operation,character,account,now-1,now+299).into_bytes();
    let rollback = root
        .decide_character_service(
            &authority,
            &node,
            "oteryn:character-authority:primary",
            ("RenameCharacter", &rollback_operation, 15),
            Input::Intent(&rollback_raw),
        )
        .await;
    assert_eq!(rollback, Decision::Transient);
    let rollback_receipts: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_character_service_receipts WHERE operation_id=$1::uuid",
    )
    .bind(&rollback_operation)
    .fetch_one(&pool)
    .await?;
    assert_eq!(rollback_receipts, 0);
    eprintln!("PG_ASSERT character_services_node_invalid_clock_rollback ok");
    sqlx::query("UPDATE service_node_clock SET value=$1")
        .bind(now)
        .execute(&pool)
        .await?;
    let ambiguous_operation = uuid(id(234));
    let ambiguous_raw=format!(r#"{{"contract_version":2,"command":"ChangeCharacterSex","variant":"PLATFORM_USER_SEX_CHANGE","issuer_authority":"OTERYN_PLATFORM_CHARACTER_AUTHORITY","issuer_decision_id":"{}","source_revision":"16","operation_id":"{}","character_id":"{}","account_id":"{}","account_id":"{}","expected_character_revision":"2","requested_sex":1,"issued_at_source":"{}","expires_at_source":"{}","audience":"OTERYN_GAME_CHARACTER_AUTHORITY"}}"#,uuid(id(235)),ambiguous_operation,character,account,account,now,now+300).into_bytes();
    let ambiguous = root
        .decide_character_service(
            &authority,
            &node,
            "oteryn:character-authority:primary",
            ("ChangeCharacterSex", &ambiguous_operation, 16),
            Input::Intent(&ambiguous_raw),
        )
        .await;
    assert_eq!(ambiguous, Decision::Conflict);
    assert_eq!(sqlx::query_scalar::<_,i64>("SELECT count(*) FROM game_character_service_receipts WHERE operation_id=$1::uuid").bind(&ambiguous_operation).fetch_one(&pool).await?,0);
    let corrected_raw=format!(r#"{{"contract_version":2,"command":"ChangeCharacterSex","variant":"PLATFORM_USER_SEX_CHANGE","issuer_authority":"OTERYN_PLATFORM_CHARACTER_AUTHORITY","issuer_decision_id":"{}","source_revision":"16","operation_id":"{}","character_id":"{}","account_id":"{}","expected_character_revision":"2","requested_sex":1,"issued_at_source":"{}","expires_at_source":"{}","audience":"OTERYN_GAME_CHARACTER_AUTHORITY"}}"#,uuid(id(235)),ambiguous_operation,character,account,now,now+300).into_bytes();
    let corrected = root
        .decide_character_service(
            &authority,
            &node,
            "oteryn:character-authority:primary",
            ("ChangeCharacterSex", &ambiguous_operation, 16),
            Input::Intent(&corrected_raw),
        )
        .await;
    assert!(matches!(corrected,Decision::Publish{ref result_code,..} if result_code=="CHAR_CMD_UNSUPPORTED"));
    eprintln!("PG_ASSERT character_services_node_ambiguous_nonterminal ok");

    let invalid_operation = uuid(id(238));
    let invalid_raw=format!(r#"{{"contract_version":2,"command":"RenameCharacter","variant":"PLATFORM_USER_RENAME","issuer_authority":"OTERYN_PLATFORM_CHARACTER_AUTHORITY","issuer_decision_id":"{}","source_revision":"18","operation_id":"{}","character_id":"{}","account_id":null,"expected_character_revision":"2","requested_name":"Invalid Vale","issued_at_source":"{}","expires_at_source":"{}","audience":"OTERYN_GAME_CHARACTER_AUTHORITY"}}"#,uuid(id(237)),invalid_operation,character,now,now+300).into_bytes();
    let invalid = root
        .decide_character_service(
            &authority,
            &node,
            "oteryn:character-authority:primary",
            ("RenameCharacter", &invalid_operation, 18),
            Input::Intent(&invalid_raw),
        )
        .await;
    assert!(matches!(invalid,Decision::Publish{ref result_code,..} if result_code=="CHAR_CMD_INTENT_INVALID"));
    assert_eq!(sqlx::query_scalar::<_,i64>("SELECT count(*) FROM game_character_service_receipts WHERE operation_id=$1::uuid AND variant='PLATFORM_USER_RENAME' AND source_revision=18 AND result_code='CHAR_CMD_INTENT_INVALID'").bind(&invalid_operation).fetch_one(&pool).await?,1);
    eprintln!("PG_ASSERT character_services_node_attributable_invalid ok");
    let after_disabled: (String, i16, String) = sqlx::query_as(
        "SELECT name,sex,character_revision::text FROM game_character_roots WHERE character_id=$1::uuid",
    )
    .bind(&character)
    .fetch_one(&pool)
    .await?;
    assert_eq!(after_disabled, before_rejected);

    let schedule_operation = uuid(id(207));
    let schedule_raw=format!(r#"{{"contract_version":2,"command":"ScheduleCharacterDeletion","variant":"PLATFORM_USER_DELETE","issuer_authority":"OTERYN_PLATFORM_CHARACTER_AUTHORITY","issuer_decision_id":"{}","source_revision":"4","operation_id":"{}","character_id":"{}","account_id":"{}","expected_character_revision":"2","issued_at_source":"{}","expires_at_source":"{}","audience":"OTERYN_GAME_CHARACTER_AUTHORITY"}}"#,uuid(id(208)),schedule_operation,character,account,now,now+300).into_bytes();
    let schedule = root
        .decide_character_service(
            &authority,
            &node,
            "oteryn:character-authority:primary",
            ("ScheduleCharacterDeletion", &schedule_operation, 4),
            Input::Intent(&schedule_raw),
        )
        .await;
    assert!(
        matches!(schedule,Decision::Publish{ref result_code,..} if result_code=="CHAR_CMD_OK"),
        "schedule must remain enabled: {schedule:?}"
    );
    let cancel_operation = uuid(id(209));
    let cancel_raw=format!(r#"{{"contract_version":2,"command":"CancelCharacterDeletion","variant":"PLATFORM_USER_CANCEL_DELETE","issuer_authority":"OTERYN_PLATFORM_CHARACTER_AUTHORITY","issuer_decision_id":"{}","source_revision":"5","operation_id":"{}","character_id":"{}","account_id":"{}","expected_character_revision":"3","deletion_operation_id":"{}","issued_at_source":"{}","expires_at_source":"{}","audience":"OTERYN_GAME_CHARACTER_AUTHORITY"}}"#,uuid(id(210)),cancel_operation,character,account,schedule_operation,now,now+300).into_bytes();
    let cancel = root
        .decide_character_service(
            &authority,
            &node,
            "oteryn:character-authority:primary",
            ("CancelCharacterDeletion", &cancel_operation, 5),
            Input::Intent(&cancel_raw),
        )
        .await;
    assert!(
        matches!(cancel,Decision::Publish{ref result_code,..} if result_code=="CHAR_CMD_OK"),
        "cancel must remain enabled: {cancel:?}"
    );

    let replay_operation = uuid(id(211));
    let replay_raw=format!(r#"{{"contract_version":2,"command":"ChangeCharacterSex","variant":"PLATFORM_USER_SEX_CHANGE","issuer_authority":"OTERYN_PLATFORM_CHARACTER_AUTHORITY","issuer_decision_id":"{}","source_revision":"7","operation_id":"{}","character_id":"{}","account_id":"{}","expected_character_revision":"4","requested_sex":1,"issued_at_source":"{}","expires_at_source":"{}","audience":"OTERYN_GAME_CHARACTER_AUTHORITY"}}"#,uuid(id(237)),replay_operation,character,account,now,now+300).into_bytes();
    let replay_bytes = b"exact stored receipt bytes".to_vec();
    sqlx::query("INSERT INTO game_character_service_receipts(operation_id,command,variant,source_revision,intent,receipt,result_code,recovery_generation,decided_at) VALUES($1::uuid,'ChangeCharacterSex','PLATFORM_USER_SEX_CHANGE',7,$2,$3,'CHAR_CMD_OK',1,$4)").bind(&replay_operation).bind(&replay_raw).bind(&replay_bytes).bind(now).execute(&pool).await?;
    let non_allowed_replay = root
        .decide_character_service(
            &authority,
            &node,
            "oteryn:character-authority:primary",
            ("ChangeCharacterSex", &replay_operation, 7),
            Input::Intent(&replay_raw),
        )
        .await;
    assert_eq!(
        non_allowed_replay,
        Decision::Publish {
            receipt: replay_bytes,
            result_code: "CHAR_CMD_OK".into()
        },
        "stored non-allowed receipt must replay byte-exactly"
    );
    Ok(())
}
