#![cfg(target_os = "linux")]

use super::*;
use crate::host_lifecycle::{
    RuntimeTarget,
    tests::{StartEvent, postgres_start},
};
use oteryn_admin_contracts::HostError;
use std::{cell::Cell, time::Duration};
use uuid::Uuid;

#[derive(Clone, Copy, Debug)]
enum LaunchChange {
    Revoke,
    CompetingRegistration,
    OwnRegistration,
    Ambiguous,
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

fn start_case(change: LaunchChange) -> Result<(), WireError> {
    run_optional(async move |pool| {
        crate::read::database::MIGRATOR.run(pool).await?;
        let node = Uuid::now_v7();
        let launch = format!("host-test-{node}");
        let secret = [17u8; 32];
        let mut tx = pool.begin().await?;
        tx.execute("SET LOCAL ROLE oteryn_game_control").await?;
        sqlx::query(
            "INSERT INTO public.game_node_bootstrap_authorizations(authorization_digest, launch_binding, issued_at)
             VALUES (sha256($1), $2, 0)",
        )
        .bind(secret.as_slice())
        .bind(&launch)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;

        let read_pool = PgPoolOptions::new()
            .max_connections(1)
            .after_connect(|conn, _| {
                Box::pin(async move {
                    conn.execute("SET ROLE oteryn_game_host_supervisor").await?;
                    Ok(())
                })
            })
            .connect_with(pool.connect_options().as_ref().clone())
            .await?;
        let target: RuntimeTarget = serde_json::from_value(serde_json::json!({
            "world_id": Uuid::now_v7(),
            "channel_id": Uuid::now_v7(),
            "launch_binding": launch
        }))?;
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
        let receipt = postgres_start(
            target,
            read_pool,
            matches!(change, LaunchChange::CompetingRegistration),
            matches!(change, LaunchChange::Ambiguous),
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
                            let consume =
                                sqlx::query("SELECT public.game_node_register($1, $2, $3)")
                                    .bind(secret.as_slice())
                                    .bind(&launch)
                                    .bind(node)
                                    .execute(&mut *tx)
                                    .await;
                            tx.rollback().await?;
                            if !launch_busy(&consume) {
                                return Err(
                                    "launch was unfenced before systemd acknowledgment".into()
                                );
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

        if matches!(change, LaunchChange::Ambiguous) {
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
            if enqueues.get() != 1
                || receipt.state != oteryn_admin_contracts::HostState::Reconciling
                || !launch_busy(&revoke)
                || !launch_busy(&consume)
            {
                return Err(format!(
                    "ambiguous enqueue released its fence: revoke succeeded={}, registration succeeded={}",
                    revoke.is_ok(),
                    consume.is_ok()
                )
                .into());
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
    })
}

fn launch_busy<T>(result: &Result<T, sqlx::Error>) -> bool {
    matches!(result, Err(sqlx::Error::Database(error)) if error.code().as_deref() == Some("55P03"))
}
