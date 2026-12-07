#![cfg(target_os = "linux")]

use super::*;
use crate::host_lifecycle::{
    tests::{StartEvent, postgres_start},
    RuntimeTarget,
};
use oteryn_admin_contracts::HostError;
use std::{cell::Cell, time::Duration};
use uuid::Uuid;

#[derive(Clone, Copy, Debug)]
enum LaunchChange {
    Revoke,
    CompetingRegistration,
    OwnRegistration,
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

fn start_case(change: LaunchChange) -> Result<(), WireError> {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    run_on_thread(async move |pool| {
        crate::read::database::MIGRATOR.run(pool).await?;
        let node = Uuid::now_v7();
        let launch = format!("host-test-{node}");
        let secret = [17u8; 32];
        sqlx::query(
            "INSERT INTO public.game_node_bootstrap_authorizations(authorization_digest, launch_binding, issued_at)
             VALUES (sha256($1), $2, 0)",
        )
        .bind(secret.as_slice())
        .bind(&launch)
        .execute(pool)
        .await?;

        let read_pool = PgPoolOptions::new()
            .max_connections(1)
            .after_connect(|conn, _| Box::pin(async move {
                conn.execute("SET ROLE oteryn_game_admin_read").await?;
                Ok(())
            }))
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
                            let lock = sqlx::query(
                                "SELECT 1 FROM public.game_node_bootstrap_authorizations
                                 WHERE launch_binding = $1 FOR UPDATE NOWAIT",
                            )
                            .bind(&launch)
                            .fetch_one(pool)
                            .await;
                            if !matches!(lock, Err(sqlx::Error::Database(error))
                                if error.code().as_deref() == Some("55P03"))
                            {
                                return Err("launch row was unfenced before systemd acknowledgment".into());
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

        if matches!(change, LaunchChange::OwnRegistration) {
            if enqueues.get() != 1 || !registered_after_ack.get() {
                return Err("the acknowledged start did not allow node registration".into());
            }
        } else if enqueues.get() != 0 || receipt.error != Some(HostError::PreconditionFailed) {
            return Err(format!("{change:?} before enqueue: expected zero enqueues, got {}", enqueues.get()).into());
        }
        Ok(())
    })
}
