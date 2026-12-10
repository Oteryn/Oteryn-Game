use super::super::client_e2e_combat_wait as client_wait;
use super::super::corpse_decay_fixtures::retire_hunted_corpse;
use super::super::fixture::Harness;
use super::super::kill_reward_e2e_fixtures::{scenario_thread, scenario_with_client_decay};
use super::TestResult;
use super::support::{count, runtime};
use super::super::client_e2e_runtime::play;
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_session::{EntityDetail, EntityKind};
use runtime::world_interaction::{Action, Command, Selection, Target, send};
use std::{future::Future, pin::Pin};

#[test]
fn client_e2e_i06_corpse_opens_before_decay_and_refuses_stale_target() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run("client-e2e-corpse-decay", || {
        scenario_with_client_decay(drive)
    })
}

fn drive<'a>(
    h: &'a Harness,
    owner: &'a ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    children: i64,
) -> Pin<Box<dyn Future<Output = TestResult> + 'a>> {
    Box::pin(async move {
        let corpse_id = owner
            .runtime
            .lock()
            .await
            .visible_corpses()
            .first()
            .ok_or("durable corpse")?
            .item
            .item_instance_id;
        play(owner, admitted, async |mut client| {
            let corpse = client.world_entities().and_then(|entities| entities.iter().find(|entity| entity.kind == EntityKind::Corpse))
                .ok_or("corpse visible to client")?;
            let handle = match corpse.detail {
                EntityDetail::Object { item_handle, .. } | EntityDetail::ObjectWithAppearance { item_handle, .. } => item_handle,
                _ => None,
            }.ok_or("corpse item handle")?;
            let command = Command { target: Target::Item(handle), action: Action::Open, selection: Some(Selection { position: corpse.position, binding: None }) };
            let entity = corpse.entity;
            assert_eq!(send(&mut client, &command).await?, "Open: completed");
            client_wait::for_client_state(&mut client, "open corpse contents", |client| {
                client.open_container().is_some_and(|view| view.container_handle == Some(handle))
            }).await?;
            let open = client.open_container().ok_or("open corpse window")?;
            assert_eq!(open.container_handle, Some(handle));
            assert_eq!(i64::try_from(open.entries.len())?, children);
            assert!(children > 0);

            retire_hunted_corpse(owner, h, corpse_id).await?;
            client_wait::for_client_state(&mut client, "decayed corpse removal and window close", |client| {
                client.world_entities().is_some_and(|entities| entities.get(&entity).is_none())
                    && client.open_container().is_some_and(|view| view.container_handle.is_none() && view.entries.is_empty())
            }).await?;
            assert_eq!(send(&mut client, &command).await?, "Target changed");
            assert!(client.open_container().is_none_or(|view| view.entries.is_empty()));
            let retired: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_item_instances i JOIN game_item_decay_retire_receipts r USING(item_instance_id) WHERE i.item_instance_id=encode($1,'hex')::uuid AND i.lifecycle=2 AND i.quantity=0)")
                .bind(corpse_id.as_slice()).fetch_one(&h.pool).await?;
            assert!(retired);
            assert_eq!(count(h, "SELECT count(*) FROM game_item_corpse_container_entries").await?, 0);
            Ok(())
        }).await
    })
}
