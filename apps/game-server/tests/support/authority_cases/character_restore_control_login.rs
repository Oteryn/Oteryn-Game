//! `oteryn-game-ops character restore` under its documented login: a member of
//! the control role runs the whole restore path, with no owner rights.
use super::*;
use native_admission_source::{
    restore_notice::{Ack, NotDelivered, Report, RestoreNotice},
    store::prey_v2::{Evidence, PreyStoreCodec},
};

const NOTICE_SOURCE: &str = "oteryn:character-authority:primary";
const STORE_SOURCE: &str = "oteryn-game/store-consumer";

#[test]
fn character_restore_completes_under_the_control_login() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || run(admin).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "control restore test thread panicked")?
        .map_err(Into::into)
}

fn run(admin: String) -> TestResult {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async move {
            let suffix = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos();
            let role = format!("restore_control_{suffix}");
            let database = Database::create(admin.clone(), "control_restore").await?;
            let result = exercise(&database, &role).await;
            let cleanup = database.cleanup().await;
            let mut admin = sqlx::PgConnection::connect(&admin).await?;
            admin
                .execute(sqlx::query(sqlx::AssertSqlSafe(format!(
                    "DROP ROLE IF EXISTS {role}"
                ))))
                .await?;
            admin.close().await?;
            result?;
            cleanup
        })
}

fn debug(error: impl std::fmt::Debug) -> String {
    format!("{error:?}")
}

/// A real login that is only a member of the control role.
async fn control_login(database: &Database, pool: &sqlx::PgPool, role: &str) -> TestResult<String> {
    for statement in [
        format!("CREATE ROLE {role} LOGIN PASSWORD '{role}-secret' IN ROLE oteryn_game_control"),
        format!("GRANT CONNECT ON DATABASE {} TO {role}", database.name),
    ] {
        sqlx::query(sqlx::AssertSqlSafe(statement))
            .execute(pool)
            .await?;
    }
    let (_, address) = database
        .url
        .split_once('@')
        .ok_or("database URL has no authority separator")?;
    Ok(format!("postgresql://{role}:{role}-secret@{address}"))
}

fn notice(predecessor: u64, event: [u8; 16]) -> RestoreNotice {
    RestoreNotice {
        source_authority: NOTICE_SOURCE.into(),
        restore_event_id: event,
        restored_generation: predecessor,
        new_recovery_generation: predecessor + 1,
        restore_point: 100,
        backup_label: "retained".into(),
    }
}

/// A wildcard for an account this store does not know: a retained refusal.
fn prey_intent(operation: u8) -> String {
    format!(
        concat!(
            r#"{{"contract_version":2,"operation_kind":"DELIVER","issuer_authority":"OTERYN_PLATFORM_STORE_AUTHORITY","source_revision":"101","#,
            r#""operation_id":"{}","order_id":"{}","entitlement_id":"{}","account_id":"{}","character_id":"{}","world_id":"{}","#,
            r#""product_id":"oteryn.prey.wildcard","product_version":"1","unit_kind":"PREY_WILDCARD","catalog_revision":"{}","offer_key":"store:prey-wildcard","#,
            r#""grant_key":"prey-wildcard","grant_revision":"1","quantity":1,"issued_at_source":"1792756800","audience":"OTERYN_GAME_STORE"}}"#,
        ),
        uuid(id(operation)),
        uuid(id(operation + 10)),
        uuid(id(operation + 20)),
        uuid(id(40)),
        uuid(id(41)),
        uuid(id(42)),
        "1".repeat(64),
    )
}

/// Ask the admission function for the successor of `predecessor`.
async fn admit(
    connection: &mut sqlx::PgConnection,
    scope: &str,
    predecessor: &str,
    digest: &[u8],
) -> TestResult<bool> {
    let event = uuid(id(90));
    Ok(sqlx::query_scalar(
        "SELECT game_character_admit_successor_recovery($1, $2::text::uuid, $3::text::numeric, $4, 900, 'game-ops')",
    )
    .bind(scope)
    .bind(event)
    .bind(predecessor)
    .bind(digest)
    .fetch_one(connection)
    .await?)
}

async fn exercise(database: &Database, role: &str) -> TestResult {
    let pool = sqlx::PgPool::connect(&database.url).await?;
    let control_url = control_login(database, &pool, role).await?;
    let control = DurabilityRoot::connect_test_runtime(&control_url)?;
    assert!(control.maintain_ready_once().await?);
    let mut direct = sqlx::PgConnection::connect(&control_url).await?;
    let superuser: bool =
        sqlx::query_scalar("SELECT rolsuper FROM pg_roles WHERE rolname=current_user")
            .fetch_one(&mut direct)
            .await?;
    assert!(!superuser);

    let retained = tempfile::tempdir_in(fence_parent())?;
    let recovery = CharacterRecoveryStore::open(retained.path(), "character-primary", "game-ops")
        .map_err(debug)?;
    let fresh = recovery.authorize_fresh_store(id(11), 100).map_err(debug)?;
    control
        .admit_fresh_character_recovery(&fresh)
        .await
        .map_err(debug)?;
    drop(fresh);

    // A node decided one Prey delivery before the backup.
    let codec = PreyStoreCodec::new(STORE_SOURCE);
    let operation = uuid(id(100));
    let raw = prey_intent(100);
    let intent = codec
        .decode_intent(&operation, raw.as_bytes())
        .map_err(debug)?;
    let original = {
        let node = DurabilityRoot::connect_test_runtime(&database.url)?;
        assert!(node.maintain_ready_once().await?);
        let seal = recovery.seal_current().map_err(debug)?;
        let authority = node.open_character_authority(&seal).await.map_err(debug)?;
        node.deliver_prey_store_v2(&authority, STORE_SOURCE, &intent, raw.as_bytes(), false)
            .await
            .map_err(debug)?
            .ok_or("the first delivery stayed unresolved")?
    };

    // The command itself: its first checks, the successor and the notice.
    assert!(!control.has_store_service_decision().await.map_err(debug)?);
    {
        let seal = recovery.seal_current().map_err(debug)?;
        control
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
    }
    let transition = recovery.begin_recovery(1, id(81), 200).map_err(debug)?;
    let pending = control
        .reconcile_character_restore(transition, &notice(1, id(81)), async {
            Report {
                result: Err(NotDelivered::Unavailable),
                attempts: 1,
            }
        })
        .await
        .map_err(debug)?;
    assert_eq!(pending.result, Err(NotDelivered::Unavailable));

    // The admission function proves the predecessor itself.
    let digest = {
        let seal = recovery.seal_current().map_err(debug)?;
        assert_eq!(seal.record().recovery_generation, 2);
        recovery_record_digest(seal.record()).map_err(debug)?
    };
    assert!(
        !admit(&mut direct, "character-primary", "2", &digest).await?,
        "a pending restore notice must refuse the next successor"
    );

    // The same request again: Platform records the notice and reconciles.
    let transition = recovery.begin_recovery(1, id(81), 200).map_err(debug)?;
    let reopened = Ack::Reconciling {
        reopened: 1,
        outstanding: 1,
    };
    let report = control
        .reconcile_character_restore(transition, &notice(1, id(81)), async {
            Report {
                result: Ok(reopened),
                attempts: 1,
            }
        })
        .await
        .map_err(debug)?;
    assert_eq!(report.result, Ok(reopened));

    assert!(!admit(&mut direct, "character-primary", "2", &[7; 32]).await?);
    assert!(!admit(&mut direct, "character-other", "2", &digest).await?);
    assert!(!admit(&mut direct, "character-primary", "1", &digest).await?);
    let refused = sqlx::query(
        "INSERT INTO game_character_recovery_admissions(authority_scope_id, recovery_generation, \
         recovery_event_id, predecessor_generation, predecessor_digest, issued_at, issuer_identity, reconciled_at) \
         VALUES ('character-primary', 3, encode($1,'hex')::uuid, 2, $2, 900, 'game-ops', 0)",
    )
    .bind(id(90).as_slice())
    .bind(digest.as_slice())
    .execute(&mut direct)
    .await;
    let state = refused
        .err()
        .and_then(|error| Some(error.as_database_error()?.code()?.into_owned()));
    assert_eq!(state.as_deref(), Some("42501"));
    let firings: i64 = sqlx::query_scalar("SELECT count(*) FROM game_world_raid_firings")
        .fetch_one(&mut direct)
        .await?;
    assert_eq!(firings, 0);

    // `--node-config`: the retained Store decisions of the restored state.
    assert_eq!(
        control
            .store_publication_generation()
            .await
            .map_err(debug)?
            .as_deref(),
        Some("2")
    );
    let registration = control
        .record_premium_store_registration(id(70), "aa".repeat(32), Some(2))
        .await
        .map_err(debug)?
        .ok_or("the Premium registration was not kept")?;
    assert_eq!(registration.0, "2");
    assert!(
        control
            .read_retained_store_delivery(id(71))
            .await
            .map_err(debug)?
            .is_none()
    );
    assert!(
        control
            .read_store_claim_source(id(71))
            .await
            .map_err(debug)?
            .is_none()
    );
    assert!(
        control
            .record_store_restore_conflict(id(71), 2, None)
            .await
            .map_err(debug)?
            .is_some()
    );
    {
        let seal = recovery.seal_current().map_err(debug)?;
        let authority = control
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = uuid(id(42));
        let start = "00000000-0000-0000-0000-000000000000";
        let outbox = control
            .pending_prey_store_receipts(&authority, &world, start)
            .await
            .map_err(debug)?;
        assert_eq!(outbox.len(), 1);
        assert_eq!(outbox[0].receipt, original);
        assert_eq!(
            control
                .deliver_prey_store_v2(&authority, STORE_SOURCE, &intent, raw.as_bytes(), true)
                .await
                .map_err(debug)?,
            Some(original.clone())
        );
        // A delivery that the backup lost stays undecided.
        let lost = prey_intent(101);
        let lost_intent = codec
            .decode_intent(&uuid(id(101)), lost.as_bytes())
            .map_err(debug)?;
        assert_eq!(
            control
                .deliver_prey_store_v2(
                    &authority,
                    STORE_SOURCE,
                    &lost_intent,
                    lost.as_bytes(),
                    true
                )
                .await
                .map_err(debug)?,
            None
        );
        let renewed = control
            .reattest_prey_store_v2(&authority, STORE_SOURCE, &operation)
            .await
            .map_err(debug)?
            .ok_or("the surviving decision was not attested")?;
        assert_ne!(renewed, original);
        let evidence = control
            .prey_store_receipt_evidence(&authority, STORE_SOURCE, &operation, &renewed)
            .await
            .map_err(debug)?;
        assert!(matches!(
            evidence,
            Some(Evidence::DeliveryDecision { no_grant: true, .. })
        ));
        control
            .acknowledge_prey_store_receipt(&authority, &operation, renewed)
            .await
            .map_err(debug)?;
        assert!(
            control
                .pending_prey_store_receipts(&authority, &world, start)
                .await
                .map_err(debug)?
                .is_empty()
        );
    }

    // A later restore chains on a predecessor that has its own predecessor.
    let transition = recovery.begin_recovery(2, id(82), 300).map_err(debug)?;
    let acknowledged = Ack::Acknowledged { reopened: 0 };
    let report = control
        .reconcile_character_restore(transition, &notice(2, id(82)), async {
            Report {
                result: Ok(acknowledged),
                attempts: 1,
            }
        })
        .await
        .map_err(debug)?;
    assert_eq!(report.result, Ok(acknowledged));
    let seal = recovery.seal_current().map_err(debug)?;
    assert_eq!(seal.record().recovery_generation, 3);
    control
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let admissions: i64 =
        sqlx::query_scalar("SELECT count(*) FROM game_character_recovery_admissions")
            .fetch_one(&pool)
            .await?;
    assert_eq!(admissions, 3);
    direct.close().await?;
    eprintln!("PG_ASSERT character restore completes under the control login");
    Ok(())
}
