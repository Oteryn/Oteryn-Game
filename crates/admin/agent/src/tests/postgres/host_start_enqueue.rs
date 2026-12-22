#![cfg(target_os = "linux")]

use super::*;
use crate::host_lifecycle::{
    RuntimeTarget,
    tests::{StartEvent, postgres_start},
};
use oteryn_admin_contracts::{HostError, HostState};
use std::{cell::Cell, time::Duration};
use uuid::Uuid;

#[derive(Clone, Copy, Debug)]
enum LaunchChange {
    Revoke,
    CompetingRegistration,
    OwnRegistration,
    Ambiguous,
    ReservationAckLost { failed: bool },
}

#[test]
fn postgres_host_start_refuses_revoked_launch() -> Result<(), WireError> {
    start_case(LaunchChange::Revoke)
}

#[test]
fn postgres_host_start_refuses_consumed_launch() -> Result<(), WireError> {
    start_case(LaunchChange::CompetingRegistration)
}

#[test]
fn postgres_host_start_releases_launch_after_enqueue_ack() -> Result<(), WireError> {
    start_case(LaunchChange::OwnRegistration)
}

#[test]
fn postgres_host_start_retains_fence_after_ambiguous_enqueue() -> Result<(), WireError> {
    start_case(LaunchChange::Ambiguous)
}

#[test]
fn postgres_host_start_reservation_commit_ack_loss() -> Result<(), WireError> {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    for failed in [false, true] {
        start_case(LaunchChange::ReservationAckLost { failed })?;
    }
    Ok(())
}

#[test]
fn postgres_host_start_console_cannot_fence_launch() -> Result<(), WireError> {
    run_optional(async |pool| {
        crate::read::database::MIGRATOR.run(pool).await?;
        let mut tx = pool.begin().await?;
        tx.execute("SET LOCAL ROLE oteryn_game_admin_read").await?;
        let (can_read, can_fence): (bool, bool) = sqlx::query_as(
            "SELECT has_function_privilege('admin_read.host_start_readiness(text,uuid,uuid)', 'EXECUTE'),
                    EXISTS (SELECT 1 FROM pg_proc p JOIN pg_namespace n ON n.oid = p.pronamespace
                        WHERE n.nspname = 'admin_read'
                          AND p.proname IN ('lock_host_start_launch', 'release_host_start_launch')
                          AND has_function_privilege(p.oid, 'EXECUTE'))",
        )
        .fetch_one(&mut *tx)
        .await?;
        tx.rollback().await?;
        if !can_read || can_fence {
            return Err(format!("console readiness={can_read}, launch fencing={can_fence}").into());
        }
        Ok(())
    })
}

#[test]
fn postgres_host_supervisor_is_scoped_to_its_assignment() -> Result<(), WireError> {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    run_on_thread(async |pool| {
        crate::read::database::MIGRATOR.run(pool).await?;
        let a = ("host-a", Uuid::now_v7(), Uuid::now_v7());
        let b = ("host-b", Uuid::now_v7(), Uuid::now_v7());
        seed_launch(pool, a.0, &[18; 32]).await?;
        seed_launch(pool, b.0, &[19; 32]).await?;
        with_supervisor(pool, a, async |a_pool| {
            with_supervisor(pool, b, async |b_pool| {
                let attempt = Uuid::now_v7();
                let reserve = "SELECT admin_read.lock_host_start_launch($1, $2)";
                let release = "SELECT admin_read.release_host_start_launch($1, $2)";
                let call = |statement, binding| {
                    sqlx::query_scalar::<_, bool>(statement).bind(binding).bind(attempt)
                };
                let available = |(binding, world, channel)| {
                    sqlx::query_scalar::<_, bool>(
                        "SELECT authorization_available FROM admin_read.host_start_readiness($1, $2, $3)",
                    )
                    .bind(binding)
                    .bind(world)
                    .bind(channel)
                };
                assert!(available(a).fetch_one(&a_pool).await?);
                assert!(available(b).fetch_one(&b_pool).await?);
                assert_denied(call(reserve, b.0).fetch_one(&a_pool).await);
                assert!(call(reserve, b.0).fetch_one(&b_pool).await?);
                assert_denied(call(release, b.0).fetch_one(&a_pool).await);
                assert!(call(release, b.0).fetch_one(&b_pool).await?);
                for target in [b, (a.0, b.1, a.2), (a.0, a.1, b.2)] {
                    assert_denied(available(target).fetch_one(&a_pool).await);
                }
                assert_denied(
                    sqlx::query("SELECT character_id FROM admin_read.online_characters")
                        .execute(&a_pool)
                        .await,
                );
                let impact = |(binding, world, channel)| {
                    sqlx::query_scalar::<_, i64>("SELECT admin_read.host_start_impact_count($1, $2, $3)")
                        .bind(binding)
                        .bind(world)
                        .bind(channel)
                };
                assert_eq!(impact(a).fetch_one(&a_pool).await?, 0);
                for target in [b, (a.0, b.1, a.2), (a.0, a.1, b.2)] {
                    assert_denied(impact(target).fetch_one(&a_pool).await);
                }
                assert!(call(reserve, a.0).fetch_one(&a_pool).await?);
                assert!(call(release, a.0).fetch_one(&a_pool).await?);
                Ok(())
            }).await
        }).await
    })
}

pub(super) fn assert_denied<T>(result: Result<T, sqlx::Error>) {
    assert!(matches!(
        result,
        Err(sqlx::Error::Database(error)) if error.code().as_deref() == Some("42501")
    ));
}

pub(super) async fn seed_launch(pool: &sqlx::PgPool, binding: &str, secret: &[u8]) -> Result<(), WireError> {
    let mut tx = pool.begin().await?;
    tx.execute("SET LOCAL ROLE oteryn_game_control").await?;
    sqlx::query(
        "INSERT INTO public.game_node_bootstrap_authorizations(authorization_digest, launch_binding, issued_at)
         VALUES (sha256($1), $2, 0)",
    )
    .bind(secret)
    .bind(binding)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

pub(super) async fn with_supervisor(
    pool: &sqlx::PgPool,
    scope: (&str, Uuid, Uuid),
    check: impl AsyncFnOnce(sqlx::PgPool) -> Result<(), WireError>,
) -> Result<(), WireError> {
    let login = format!("host_test_{}", Uuid::now_v7().simple());
    let password = Uuid::now_v7().simple().to_string();
    let options = pool.connect_options();
    let database = options.get_database().ok_or("missing test database")?;
    if !database
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
    {
        return Err("invalid test database name".into());
    }
    pool.execute(sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
        "CREATE ROLE {login} LOGIN PASSWORD '{password}';
         GRANT oteryn_game_host_supervisor TO {login} WITH SET TRUE, INHERIT FALSE;
         GRANT CONNECT ON DATABASE {database} TO {login}"
    ))))
    .await?;
    let result = async {
        sqlx::query(
            "INSERT INTO admin_read.host_start_assignments (login_role, launch_binding, world_id, channel_id)
             VALUES ($1::text::regrole, $2, $3, $4)",
        )
        .bind(&login)
        .bind(scope.0)
        .bind(scope.1)
        .bind(scope.2)
        .execute(pool)
        .await?;
        let read_pool = PgPoolOptions::new()
            .max_connections(1)
            .after_connect(|conn, _| {
                Box::pin(async move {
                    conn.execute("SET ROLE oteryn_game_host_supervisor").await?;
                    Ok(())
                })
            })
            .connect_with(options.as_ref().clone().username(&login).password(&password))
            .await?;
        let result = check(read_pool.clone()).await;
        read_pool.close().await;
        result
    }.await;
    pool.execute(sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
        "REVOKE CONNECT ON DATABASE {database} FROM {login};
         DROP ROLE {login}"
    ))))
    .await?;
    result
}

fn start_case(change: LaunchChange) -> Result<(), WireError> {
    run_optional(async move |pool| prepare_start(pool, change).await)
}

async fn prepare_start(pool: &sqlx::PgPool, change: LaunchChange) -> Result<(), WireError> {
    crate::read::database::MIGRATOR.run(pool).await?;
    let node = Uuid::now_v7();
    let launch = format!("host-test-{node}");
    let secret = [17u8; 32];
    seed_launch(pool, &launch, &secret).await?;
    let world = Uuid::now_v7();
    let channel = Uuid::now_v7();
    let target: RuntimeTarget = serde_json::from_value(serde_json::json!({
        "world_id": world,
        "channel_id": channel,
        "launch_binding": launch
    }))?;
    with_supervisor(pool, (&launch, world, channel), async |read_pool| {
        let enqueues = Cell::new(0);
        let registered_after_ack = Cell::new(false);
        let register = async || {
            tokio::time::timeout(
                Duration::from_secs(3),
                sqlx::query("SELECT public.game_node_register($1, $2, $3)")
                    .bind(secret.as_slice())
                    .bind(&launch)
                    .bind(node)
                    .execute(pool),
            )
            .await??;
            Ok::<_, WireError>(())
        };
        let lost_reservation_ack = matches!(change, LaunchChange::ReservationAckLost { .. });
        let receipt = postgres_start(
            target,
            read_pool,
            matches!(
                change,
                LaunchChange::CompetingRegistration | LaunchChange::ReservationAckLost { failed: true }
            ),
            matches!(change, LaunchChange::Ambiguous),
            lost_reservation_ack,
            async |event| {
                match (event, change) {
                    (StartEvent::AfterAvailability, LaunchChange::Revoke) => {
                        sqlx::query("SELECT public.game_node_revoke_bootstrap_authorization($1)")
                            .bind(secret.as_slice())
                            .execute(pool)
                            .await?;
                    }
                    (StartEvent::AfterAvailability, LaunchChange::CompetingRegistration) => {
                        register().await?;
                    }
                    (StartEvent::Enqueue, _) => {
                        enqueues.set(enqueues.get() + 1);
                        if matches!(change, LaunchChange::OwnRegistration) {
                            let mut tx = pool.begin().await?;
                            let consume = sqlx::query("SELECT public.game_node_register($1, $2, $3)")
                                .bind(secret.as_slice())
                                .bind(&launch)
                                .bind(node)
                                .execute(&mut *tx)
                                .await;
                            tx.rollback().await?;
                            if !launch_busy(&consume) {
                                return Err("launch was unfenced before systemd acknowledgment".into());
                            }
                        }
                    }
                    (StartEvent::AfterEnqueue, LaunchChange::OwnRegistration) => {
                        register().await?;
                        registered_after_ack.set(true);
                    }
                    _ => {}
                }
                Ok(())
            },
        )
        .await?;

        if lost_reservation_ack || matches!(change, LaunchChange::Ambiguous) {
            let mut tx = pool.begin().await?;
            tx.execute("SET LOCAL ROLE oteryn_game_control").await?;
            let revoke = sqlx::query("SELECT public.game_node_revoke_bootstrap_authorization($1)")
                .bind(secret.as_slice())
                .execute(&mut *tx)
                .await;
            tx.rollback().await?;
            let mut tx = pool.begin().await?;
            tx.execute("SET LOCAL ROLE oteryn_game_runtime").await?;
            let consume = sqlx::query("SELECT public.game_node_register($1, $2, $3)")
                .bind(secret.as_slice())
                .bind(&launch)
                .bind(node)
                .execute(&mut *tx)
                .await;
            tx.rollback().await?;
            let expected_enqueues = u32::from(!lost_reservation_ack);
            if enqueues.get() != expected_enqueues
                || receipt.state != HostState::Reconciling
                || !launch_busy(&revoke)
                || !launch_busy(&consume)
            {
                return Err(format!(
                    "{change:?}: expected {expected_enqueues} enqueues, got {}; state={:?}, revoke succeeded={}, registration succeeded={}",
                    enqueues.get(),
                    receipt.state,
                    revoke.is_ok(),
                    consume.is_ok()
                )
                .into());
            }
            if lost_reservation_ack {
                let attempt: Uuid = serde_json::from_value(serde_json::to_value(&receipt.audit_id)?)?;
                let marker: Option<Uuid> = sqlx::query_scalar(
                    "SELECT host_start_attempt FROM public.game_node_bootstrap_authorizations
                     WHERE launch_binding = $1",
                )
                .bind(&launch)
                .fetch_one(pool)
                .await?;
                assert_eq!(marker, Some(attempt));
            }
        } else if matches!(change, LaunchChange::OwnRegistration) {
            if enqueues.get() != 1 || !registered_after_ack.get() {
                return Err("the acknowledged start did not allow node registration".into());
            }
        } else if enqueues.get() != 0 || receipt.error != Some(HostError::PreconditionFailed) {
            return Err(format!(
                "{change:?} before enqueue: expected zero enqueues, got {}",
                enqueues.get()
            )
            .into());
        }
        Ok(())
    }).await
}

fn launch_busy<T>(result: &Result<T, sqlx::Error>) -> bool {
    matches!(result, Err(sqlx::Error::Database(error)) if error.code().as_deref() == Some("55P03"))
}
