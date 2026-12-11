use crate::bestiary_postgres_harness::{self as fixture, Harness, TestResult, debug, id};
use crate::durability::DurabilityRoot;
use crate::durability::admission_authority_guards::AdmissionGuardStore;
use crate::durability::fresh_admission::{
    ExpiredLossReleaseV1, FreshAdmissionDecision, FreshAdmissionStore, OfflineSessionRelease,
};
use crate::foundation::admission_authority_publication::{
    AdmissionAuthorityGuardKeyV1, AdmissionAuthorityPublicationV1,
};
use crate::foundation::fresh_admission_durability::FreshAdmissionDurableOutcomeV1;
use crate::foundation::{AuthenticatedTransportRefV1, CharacterId, GameSessionId};
use oteryn_gameplay_dispatch::gameplay_transport::composed_test_owner::fresh_fixture::fresh::Source;
use sqlx::Connection;

pub(super) const EPOCH: i64 = 7;
pub(super) const SOURCE: &str = "locator-test-readiness";
const ACCOUNT: &str = "28020304-0506-7008-800a-0b0c0d0e0f28";

pub(super) fn run(
    name: &'static str,
    case: impl AsyncFnOnce(&Harness) -> TestResult + Send + 'static,
) -> TestResult {
    let Some(admin) = fixture::configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            fixture::runtime()
                .map_err(debug)?
                .block_on(async {
                    let h = Harness::create_with_admission_seed(admin, name, true, false).await?;
                    let result = case(&h).await;
                    h.cleanup().await?;
                    result?;
                    println!("RECOVERY_LOCATOR_PG_EXECUTED {name}");
                    Ok::<(), Box<dyn std::error::Error>>(())
                })
                .map_err(debug)
        })?
        .join()
        .unwrap_or_else(|failure| std::panic::resume_unwind(failure))
        .map_err(Into::into)
}

pub(super) async fn bind_assignment(h: &Harness) -> TestResult {
    let scope = fixture::scope()?;
    let assignment = h
        .root
        .read_runtime_scope_assignment(scope)
        .await
        .map_err(debug)?
        .ok_or("assignment missing")?;
    DurabilityRoot::bind_recovery_locator_assignment(
        &h.pool,
        &assignment,
        h.node.fact(),
        EPOCH,
        SOURCE,
    )
    .await?;
    Ok(())
}

pub(super) async fn assert_row(h: &Harness, expected: Option<(bool, i64)>) -> TestResult {
    let row: Option<(bool, i64, i64, i64, String, i64, bool)> = sqlx::query_as(
        "SELECT present,locator_revision,assignment_epoch,scope_ownership_generation::bigint,
                source_authority,delivered_revision,committed_at<=clock_timestamp()
         FROM game_recovery_locator_outbox
         WHERE character_id=encode($1,'hex')::uuid AND world_id=encode($2,'hex')::uuid
           AND channel_id=encode($3,'hex')::uuid AND account_id=$4::text::uuid",
    )
    .bind(id(41).as_slice())
    .bind(id(42).as_slice())
    .bind(id(43).as_slice())
    .bind(ACCOUNT)
    .fetch_optional(&h.pool)
    .await?;
    assert_eq!(
        row,
        expected.map(|(present, revision)| (present, revision, EPOCH, 1, SOURCE.into(), 0, true))
    );
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM game_recovery_locator_outbox")
        .fetch_one(&h.pool)
        .await?;
    assert_eq!(count, i64::from(expected.is_some()));
    Ok(())
}

#[test]
fn recovery_locator_rolled_back_placement_leaves_no_row() -> TestResult {
    run("locator_fresh", async |h| {
        bind_assignment(h).await?;
        assert_row(h, None).await?;
        let now: i64 =
            sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
                .fetch_one(&h.pool)
                .await?;
        let mut readiness = Source::new(now)?;
        readiness
            .rows
            .retain(|row| matches!(row.key, AdmissionAuthorityGuardKeyV1::Runtime(_)));
        h.root
            .publish_runtime_readiness(
                &h.node,
                &AdmissionAuthorityPublicationV1::prepare(&readiness, now).map_err(debug)?,
            )
            .await
            .map_err(debug)?;
        let mut claims = Source::new(now)?;
        claims
            .rows
            .retain(|row| !matches!(row.key, AdmissionAuthorityGuardKeyV1::Runtime(_)));
        AdmissionGuardStore::from_root(h.root.clone())
            .publish(&AdmissionAuthorityPublicationV1::prepare(&claims, now).map_err(debug)?)
            .await
            .map_err(debug)?;
        let store = FreshAdmissionStore::from_root(h.root.clone());
        let request = Source::new(now)?.request()?;
        // An independently revalidated owner refusal must leave both the
        // session and locator absent. The exact same prepared request then commits.
        assert!(matches!(
            store
                .commit_revalidated(
                    &request,
                    Some(Box::new(|_| {
                        Box::pin(async { Ok(FreshAdmissionDecision::StaleAuthority) })
                    }))
                )
                .await?,
            FreshAdmissionDurableOutcomeV1::RejectedStaleAuthority
        ));
        assert_row(h, None).await?;
        assert!(matches!(
            store.commit(&request).await?,
            FreshAdmissionDurableOutcomeV1::Committed(_)
        ));
        assert_row(h, Some((true, 1))).await?;
        assert!(matches!(
            store.commit(&request).await?,
            FreshAdmissionDurableOutcomeV1::ExistingCommitted(_)
        ));
        assert_row(h, Some((true, 1))).await
    })
}

#[test]
fn recovery_locator_assignment_binding_matches_the_schema_generation_range() -> TestResult {
    run("locator_generation_range", async |h| {
        let mut assignment = h
            .root
            .read_runtime_scope_assignment(fixture::scope()?)
            .await
            .map_err(debug)?
            .ok_or("Channel assignment")?;
        for generation in [9_007_199_254_740_992, u64::MAX] {
            // Seed high-water values that would take trillions of valid replacements
            // to reach. Exercise the real locator binding with the resulting row.
            let mut tx = h.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role=replica")
                .execute(&mut *tx)
                .await?;
            sqlx::query(
                "UPDATE game_runtime_scope_assignments SET ownership_generation=$1::text::numeric",
            )
            .bind(generation.to_string())
            .execute(&mut *tx)
            .await?;
            tx.commit().await?;
            assignment.ownership_generation = generation;
            let result = DurabilityRoot::bind_recovery_locator_assignment(
                &h.pool,
                &assignment,
                h.node.fact(),
                EPOCH,
                SOURCE,
            )
            .await;
            assert!(result.is_ok(), "schema generation {generation}: {result:?}");
        }
        assignment.ownership_generation = 0;
        assert!(
            DurabilityRoot::bind_recovery_locator_assignment(
                &h.pool,
                &assignment,
                h.node.fact(),
                EPOCH,
                SOURCE,
            )
            .await
            .is_err()
        );
        Ok(())
    })
}

#[test]
fn recovery_locator_fresh_commit_without_a_binding_stays_pending() -> TestResult {
    run("locator_unbound_fresh", async |h| {
        super::engnpc2_live_transport::fresh(h).await?;
        assert_unbound(h, Some((true, 1, 0))).await
    })
}

async fn assert_unbound(h: &Harness, expected: Option<(bool, i64, i64)>) -> TestResult {
    let row = sqlx::query_as(
        "SELECT present,locator_revision,delivered_revision FROM game_recovery_locator_outbox
         WHERE character_id=encode($1,'hex')::uuid AND world_id=encode($2,'hex')::uuid
           AND channel_id=encode($3,'hex')::uuid AND account_id=$4::text::uuid",
    )
    .bind(id(41).as_slice())
    .bind(id(42).as_slice())
    .bind(id(43).as_slice())
    .bind(ACCOUNT)
    .fetch_optional(&h.pool)
    .await?;
    assert_eq!(row, expected);
    Ok(())
}

#[test]
fn recovery_locator_terminal_release_advances_once() -> TestResult {
    run("locator_release", async |h| {
        bind_assignment(h).await?;
        super::engnpc2_live_transport::fresh(h).await?;
        let store = FreshAdmissionStore::from_root(h.root.clone());
        let session = GameSessionId::decode(&id(50)).map_err(debug)?;
        let wrong = AuthenticatedTransportRefV1::decode(&[8; 16]).map_err(debug)?;
        let transport = AuthenticatedTransportRefV1::decode(&[9; 16]).map_err(debug)?;
        assert_eq!(
            store
                .release_logout_session(session, ACCOUNT, wrong)
                .await?,
            ExpiredLossReleaseV1::NotApplicable
        );
        assert_row(h, Some((true, 1))).await?;
        assert!(matches!(
            store
                .release_logout_session(session, ACCOUNT, transport)
                .await?,
            ExpiredLossReleaseV1::Released { .. }
        ));
        assert_row(h, Some((false, 2))).await?;
        assert_eq!(
            store
                .release_logout_session(session, ACCOUNT, transport)
                .await?,
            ExpiredLossReleaseV1::Terminal
        );
        assert_row(h, Some((false, 2))).await
    })
}

#[test]
fn recovery_locator_offline_release_fences_and_rolls_back() -> TestResult {
    run("locator_offline", async |h| exercise_offline(h, true).await)
}

#[test]
fn recovery_locator_offline_release_of_pre_migration_session_stays_pending() -> TestResult {
    run("locator_unbound_offline", async |h| {
        exercise_offline(h, false).await
    })
}

pub(super) async fn exercise_offline(h: &Harness, bound: bool) -> TestResult {
    if bound {
        bind_assignment(h).await?;
    }
    super::engnpc2_live_transport::fresh(h).await?;
    if !bound {
        // Model a session committed before the migration created the outbox.
        sqlx::query("DELETE FROM game_recovery_locator_outbox")
            .execute(&h.pool)
            .await?;
    }
    offline_logout(h, bound).await
}

pub(super) async fn offline_logout(h: &Harness, bound: bool) -> TestResult {
    h.root
        .revoke_node_registration(h.node.fact())
        .await
        .map_err(debug)?;

    let deployment = format!("test:{}", uuid(70));
    let operator = "locator-operator";
    let database: String = sqlx::query_scalar("SELECT quote_ident(current_database())")
        .fetch_one(&h.pool)
        .await?;
    // The existing SQL gate checks the database setting in pg_db_role_setting.
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "ALTER DATABASE {} SET oteryn.offline_deployment = '{}'",
        database, deployment,
    )))
    .execute(&h.pool)
    .await?;
    sqlx::query("INSERT INTO game_admin_offline_executor_actors VALUES ((session_user::regrole)::oid,$1,$2::text::name)")
            .bind(&deployment).bind(operator).execute(&h.pool).await?;

    let store = FreshAdmissionStore::from_root(h.root.clone());
    let mut connection = h.pool.acquire().await?;
    for (generation, commit) in [(2, false), (1, false), (1, true)] {
        let request = serde_json::to_vec(&serde_json::json!({
            "version": 1, "operation_id": uuid(71), "world_id": uuid(42),
            "deployment": deployment, "operator": operator, "reason": "locator PG case",
            "action": {"action": "logout", "request": {
                "character": uuid(41), "session": uuid(50), "generation": generation, "require_kick": false
            }},
        }))?;
        let mut tx = connection.begin().await?;
        sqlx::query("SET LOCAL transaction_timeout='1000ms'")
            .execute(&mut *tx)
            .await?;
        sqlx::query("SELECT game_admin_offline_lock_executor_slot()")
            .execute(&mut *tx)
            .await?;
        let release = store
            .release_offline_session(
                &mut tx,
                OfflineSessionRelease {
                    world: fixture::scope()?.world_id(),
                    character: CharacterId::decode(&id(41)).map_err(debug)?,
                    session: GameSessionId::decode(&id(50)).map_err(debug)?,
                    connection_generation: generation,
                    require_kick: false,
                },
                &request,
            )
            .await;
        if generation == 2 {
            assert!(matches!(
                release,
                Err(crate::durability::offline_character::OfflineCharacterError::StaleTarget)
            ));
        } else {
            release.map_err(debug)?;
        }
        // The release can stage a tombstone, but a reporter cannot see it
        // from a separate connection before the outer executor COMMIT.
        if bound {
            assert_row(h, Some((true, 1))).await?;
        } else {
            assert_unbound(h, None).await?;
        }
        if commit {
            tx.commit().await?;
        } else {
            tx.rollback().await?;
        }
        if bound {
            assert_row(h, Some(if commit { (false, 2) } else { (true, 1) })).await?;
        } else {
            assert_unbound(h, commit.then_some((false, 1, 0))).await?;
        }
    }
    Ok(())
}

pub(super) fn uuid(tag: u8) -> String {
    production_server::node::uuid_text(&id(tag))
}

#[test]
fn recovery_locator_rollback_refuses_undelivered() -> TestResult {
    run("locator_down", async |h| {
        bind_assignment(h).await?;
        super::engnpc2_live_transport::fresh(h).await?;
        let drop_outbox = "SELECT game_drop_recovery_locator_outbox()";
        let error = sqlx::query(drop_outbox)
            .execute(&h.pool)
            .await
            .err()
            .ok_or("rollback unexpectedly dropped an undelivered locator")?;
        assert_eq!(
            error
                .as_database_error()
                .and_then(|db| db.code())
                .as_deref(),
            Some("55000")
        );
        assert_row(h, Some((true, 1))).await?;
        sqlx::query("UPDATE game_recovery_locator_outbox SET delivered_revision=locator_revision")
            .execute(&h.pool)
            .await?;
        sqlx::query(drop_outbox).execute(&h.pool).await?;
        let (dropped, restored, ledger_removed): (bool, bool, bool) = sqlx::query_as(
            "SELECT to_regclass('game_recovery_locator_outbox') IS NULL,
                    has_function_privilege('oteryn_game_offline_executor','game_admin_offline_terminal(bytea,bigint,text)','EXECUTE'),
                    NOT EXISTS (SELECT 1 FROM _sqlx_migrations WHERE version IN (3701, 3702))",
        ).fetch_one(&h.pool).await?;
        assert!(dropped && restored && ledger_removed);
        oteryn_gameplay_durability::GAME_MIGRATOR
            .run(&h.pool)
            .await?;
        assert_row(h, None).await?;
        Ok(())
    })
}

#[test]
fn recovery_locator_migration_upgrades_staging_schema() -> TestResult {
    let Some(admin) = fixture::configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            fixture::runtime().map_err(debug)?.block_on(async {
                let database = super::Database::create_at(admin, "locator_up", Some(3700)).await?;
                let result: TestResult = async {
                    let mut connection = sqlx::PgConnection::connect(&database.url).await?;
                    let probe = "SELECT count(*) FROM game_recovery_locator_outbox";
                    let error = sqlx::query_scalar::<_, i64>(probe).fetch_one(&mut connection).await
                        .err().ok_or("outbox unexpectedly exists on staging")?;
                    assert_eq!(error.as_database_error().and_then(|db| db.code()).as_deref(), Some("42P01"));
                    println!("RECOVERY_LOCATOR_PG_RED staging migration 3700 SQLSTATE 42P01");
                    oteryn_gameplay_durability::GAME_MIGRATOR.run(&mut connection).await?;
                    assert_eq!(sqlx::query_scalar::<_, i64>(probe).fetch_one(&mut connection).await?, 0);
                    let grants: (bool, bool, bool, bool) = sqlx::query_as(
                        "SELECT has_table_privilege('oteryn_game_runtime','game_recovery_locator_outbox','INSERT'),
                                has_table_privilege('oteryn_game_control','game_recovery_locator_outbox','SELECT'),
                                has_table_privilege('oteryn_game_control','game_recovery_locator_outbox','UPDATE'),
                                has_table_privilege('oteryn_game_offline_executor','game_recovery_locator_outbox','UPDATE')",
                    ).fetch_one(&mut connection).await?;
                    assert_eq!(grants, (true, true, false, false));
                    connection.close().await?;
                    println!("RECOVERY_LOCATOR_PG_EXECUTED locator_up");
                    Ok(())
                }.await;
                database.cleanup().await?;
                result
            }).map_err(debug)
        })?.join().unwrap_or_else(|failure| std::panic::resume_unwind(failure)).map_err(Into::into)
}

#[test]
fn recovery_locator_forward_migration_preserves_published_and_conflicted_rows() -> TestResult {
    let Some(admin) = fixture::configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            fixture::runtime().map_err(debug)?.block_on(async {
                let database = super::Database::create_at(admin, "locator_forward", Some(3701)).await?;
                let result: TestResult = async {
                    let mut connection = sqlx::PgConnection::connect(&database.url).await?;
                    sqlx::query("INSERT INTO game_recovery_locator_assignments VALUES ($1::uuid, $2::uuid, 3, 4, $3)")
                        .bind(uuid(21)).bind(uuid(22)).bind(SOURCE).execute(&mut connection).await?;
                    sqlx::query("INSERT INTO game_recovery_locator_outbox
                        (character_id, account_id, world_id, channel_id, present, assignment_epoch,
                         scope_ownership_generation, locator_revision, committed_at, delivered_revision,
                         conflicted_revision, source_authority)
                        VALUES ($1::uuid, $2::uuid, $3::uuid, $4::uuid, true, 4, 3, 7, TIMESTAMPTZ '2026-12-01T00:00:00Z', 7, 0, $5),
                               ($6::uuid, $2::uuid, $3::uuid, $4::uuid, false, 4, 3, 8, TIMESTAMPTZ '2026-12-02T00:00:00Z', 6, 8, $5)")
                        .bind(uuid(23)).bind(uuid(24)).bind(uuid(21)).bind(uuid(22)).bind(SOURCE).bind(uuid(25))
                        .execute(&mut connection).await?;
                    let outbox = "SELECT to_jsonb(o) - 'conflicted_revision' FROM game_recovery_locator_outbox o ORDER BY character_id";
                    let binding = "SELECT to_jsonb(a) FROM game_recovery_locator_assignments a";
                    let rows: Vec<serde_json::Value> = sqlx::query_scalar(outbox).fetch_all(&mut connection).await?;
                    let assignment: serde_json::Value = sqlx::query_scalar(binding).fetch_one(&mut connection).await?;
                    assert_eq!(rows.len(), 2);
                    // The fixture has no session custody. Check 3702's
                    // wire compatibility before 3704 repairs orphaned PRESENT rows.
                    let delivery = oteryn_gameplay_durability::GAME_MIGRATOR
                        .iter().find(|migration| migration.version == 3702)
                        .ok_or("3702 migration")?;
                    sqlx::migrate::Migrate::apply(&mut connection, "_sqlx_migrations", delivery).await?;
                    let upgraded: Vec<serde_json::Value> = sqlx::query_scalar(outbox).fetch_all(&mut connection).await?;
                    assert_eq!(upgraded, rows);
                    assert_eq!(sqlx::query_scalar::<_, serde_json::Value>(binding).fetch_one(&mut connection).await?, assignment);
                    // Use the serving 3701 reporter's bind types, poll and in-flight 409 UPDATE.
                    sqlx::query("SET ROLE oteryn_game_runtime").execute(&mut connection).await?;
                    let next = sqlx::query(r#"SELECT character_id::text AS character, account_id::text AS account,
                      source_authority AS source, present, locator_revision AS revision,
                      to_char(committed_at AT TIME ZONE 'UTC','YYYY-MM-DD"T"HH24:MI:SS"Z"') AS committed
               FROM game_recovery_locator_outbox
               WHERE world_id=$1::text::uuid AND channel_id=$2::text::uuid
                 AND scope_ownership_generation=$3 AND assignment_epoch=$4
                 AND locator_revision>delivered_revision AND locator_revision>conflicted_revision
                 AND committed_at<=clock_timestamp()
                 AND character_id>coalesce($5::text::uuid,'00000000-0000-0000-0000-000000000000'::uuid)
               ORDER BY character_id LIMIT 1"#)
                        .bind(uuid(21)).bind(uuid(22)).bind(3_i64).bind(4_i64).bind(None::<String>)
                        .fetch_optional(&mut connection).await?;
                    assert!(next.is_none(), "3701 still suppresses its known conflicts");
                    let conflict = sqlx::query("UPDATE game_recovery_locator_outbox SET conflicted_revision=locator_revision
                         WHERE character_id=$1::text::uuid AND locator_revision=$2 AND assignment_epoch=$3")
                        .bind(uuid(25)).bind(8_i64).bind(4_i64).execute(&mut connection).await?;
                    assert_eq!(conflict.rows_affected(), 1);
                    sqlx::query("RESET ROLE").execute(&mut connection).await?;
                    let pending: i64 = sqlx::query_scalar(
                        "SELECT count(*) FROM game_recovery_locator_outbox WHERE locator_revision > delivered_revision"
                    ).fetch_one(&mut connection).await?;
                    assert_eq!(pending, 1);

                    // An exhausted revision cannot identify a new payload.
                    const INT53_MAX: i64 = (1_i64 << 53) - 1;
                    sqlx::query("INSERT INTO game_recovery_locator_outbox
                        (character_id, account_id, world_id, channel_id, present, locator_revision, committed_at)
                        VALUES ($1::uuid, $2::uuid, $3::uuid, $4::uuid, true, $5, clock_timestamp())")
                        .bind(uuid(26)).bind(uuid(24)).bind(uuid(21)).bind(uuid(22)).bind(INT53_MAX)
                        .execute(&mut connection).await?;
                    oteryn_gameplay_durability::GAME_MIGRATOR.run(&mut connection).await?;
                    let repaired: Vec<(bool, i64, i64, i64)> = sqlx::query_as(
                        "SELECT present, locator_revision, delivered_revision, conflicted_revision
                         FROM game_recovery_locator_outbox ORDER BY character_id LIMIT 4",
                    ).fetch_all(&mut connection).await?;
                    assert_eq!(repaired, [(false, 8, 7, 0), (false, 8, 6, 8), (true, INT53_MAX, 0, 0)]);
                    connection.close().await?;
                    println!("RECOVERY_LOCATOR_PG_EXECUTED locator_forward");
                    Ok(())
                }.await;
                database.cleanup().await?;
                result
            }).map_err(debug)
        })?.join().unwrap_or_else(|failure| std::panic::resume_unwind(failure)).map_err(Into::into)
}


#[test]
fn recovery_locator_3702_can_be_replayed() -> TestResult {
    run("locator_migration_replay", async |h| {
        sqlx::raw_sql(include_str!("../../../migrations/3702_recovery_locator_delivery.sql"))
            .execute(&h.pool).await?;
        Ok(())
    })
}
