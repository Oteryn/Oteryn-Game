use crate::bestiary_postgres_harness::{self as fixture, Harness, TestResult, debug, id};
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

const EPOCH: i64 = 7;
const SOURCE: &str = "locator-test-readiness";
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
    h.root
        .bind_recovery_locator_assignment(&assignment, h.node.fact(), EPOCH, SOURCE.into())
        .await?;
    Ok(())
}

pub(super) async fn assert_row(h: &Harness, expected: Option<(bool, i64)>) -> TestResult {
    let row: Option<(bool, i64, i64, i64, String, i64, bool)> = sqlx::query_as(
        "SELECT present,locator_revision,assignment_epoch,scope_ownership_generation,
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
    run("locator_offline", async |h| {
        bind_assignment(h).await?;
        super::engnpc2_live_transport::fresh(h).await?;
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
            assert_row(h, Some((true, 1))).await?;
            if commit {
                tx.commit().await?;
            } else {
                tx.rollback().await?;
            }
            assert_row(h, Some(if commit { (false, 2) } else { (true, 1) })).await?;
        }
        Ok(())
    })
}

fn uuid(tag: u8) -> String {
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
                    NOT EXISTS (SELECT 1 FROM _sqlx_migrations WHERE version=3701)",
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
