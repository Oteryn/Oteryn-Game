use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session, reset};
use crate::content::native_gameplay::test_support::activated_with_loot_tables;
use crate::foundation::ChannelContentPin;

const BACKPACK: &str = "oteryn:item.tibia.i2854";
const MAGIC: &str = "oteryn:item.tibia.i28525";
const GOLD: &str = "oteryn:item.tibia.i3031";
const PLATINUM: &str = "oteryn:item.tibia.i3035";

use crate::gameplay_transport::{
    capabilities::SelectedCapabilities,
    connection::{ControlLossResult, FirstEntryOutcome, FreshAdmissionAuthority, UseCommand},
    item_view::ItemKey,
};
use oteryn_protocol_oteryn::world_object::UseDisposition;
use std::time::Duration;

#[test]
fn committed_automatic_tick_survives_lost_completion_and_reconnect_once() -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| scenario().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "automatic converter PostgreSQL thread panicked")??;
    eprintln!(
        "POSTGRES_CASE_COMPLETED committed_automatic_tick_survives_lost_completion_and_reconnect_once"
    );
    Ok(())
}

fn scenario() -> TestResult {
    run(async |admin| {
        reset();
        let h =
            Harness::create_with_admission_seed(admin, "e03_clock_reconnect", true, false).await?;
        let recovery_source = super::house_transfer_fixtures::RecoverySource::start(&h).await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
        let (controller, pin) = activated_with_loot_tables(world, None);
        let active = controller.active().ok_or("active")?;
        let native = active.native_gameplay().ok_or("native")?;
        let index = native.item_index().ok_or("item index")?;
        let definition = |key: &str| {
            index
                .definition_ref("Item", key, "definition-r1")
                .ok_or("item definition")
        };
        let (bytes, pins) = crate::map::boot::tests::bundle_with_item_ids(
            (BACKPACK, definition(BACKPACK)?.get() - 1),
            (PLATINUM, definition(PLATINUM)?.get() - 1),
        );
        let base = crate::map::load(&bytes, &pins).map_err(debug)?;
        let map = crate::map::boot::boot(
            &bytes,
            &crate::map::boot::BootPins {
                map_revision: crate::map::overlay::map_revision(&base),
                bundle: pins,
                start: crate::map::overlay::TilePos {
                    x: 2,
                    y: 0,
                    floor: -7,
                },
            },
            world,
            crate::foundation::ChannelId::decode(&id(43)).map_err(debug)?,
            |key| {
                Some(crate::map::facts::ItemDefinition {
                    reference: definition(key).ok()?,
                    solid: Some(false),
                    blocks_projectile: false,
                    pickupable: true,
                    door: false,
                })
            },
        )
        .map_err(debug)?;
        let room = pin.qualified_room().clone();
        let cells = map.movement_cells(room.movement_cells()).map_err(debug)?;
        let channel_pin = ChannelContentPin::from_activation(
            world,
            pin.activation_sequence(),
            pin.identity().server_artifact_digest(),
            pin.identity().client_artifact_digest(),
            pin.frame_binding().digest(),
            pin.qualified_room().map_revision_digest(),
            (2, 0, 7),
        );
        let deps = Dependencies::with_content(
            channel_pin,
            room,
            crate::spell::cast::v1_spell_book().map_err(debug)?,
        )?;
        let mut owner = deps.owner(&h, &authority);
        owner.evidence = &recovery_source.evidence;
        owner.active_generation = Some(active);
        owner.movement_cells = (&cells).into();
        super::item_look_fixtures::seed_main_backpack(&h, &[(MAGIC, 1), (GOLD, 100), (GOLD, 99)])
            .await?;
        deps.initialize(&owner).await;
        deps.runtime
            .lock()
            .await
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1) ON CONFLICT DO NOTHING").bind(id(41).as_slice()).execute(&h.pool).await?;
        super::tutorial_vitals_fixture::publish_native_activation(&h, &pin).await?;

        let mut admitted = deps.admitted;
        let session = admitted.game_session_id;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.item_fence = Some(
            owner
                .current_quest_fence(session)
                .await
                .map_err(|_| "fence")?
                .ok_or("current fence")?
                .item_fence(),
        );
        admitted.continuity.selected_capabilities = SelectedCapabilities::select(
            owner.offered_capabilities(),
            &[4, 6, 11, 12, 14, 15, 18, 171],
        )
        .ok_or("capabilities")?;
        owner.states.command_ingress.admit(session);
        let command = UseCommand {
            game_session_id: session,
            command_id: 1,
            item_fence: admitted.item_fence,
        };
        let toggled = owner
            .use_item_completion(deps.actor, command, ItemKey::Instance(id(71)))
            .await
            .ok_or("magic converter toggle")?;
        assert_eq!(toggled.disposition, UseDisposition::Committed);

        let mut lock = h.pool.begin().await?;
        let blocker: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
            .fetch_one(&mut *lock)
            .await?;
        sqlx::query("LOCK TABLE game_coin_exchange_receipts IN SHARE MODE")
            .execute(&mut *lock)
            .await?;
        let clocks = &owner.states.timed_items.magic_converters;
        let wait_blocked = async {
            loop {
                let blocked: bool = sqlx::query_scalar(
                    "SELECT EXISTS(SELECT 1 FROM pg_stat_activity WHERE datname=current_database()
                     AND $1=ANY(pg_blocking_pids(pid)) AND query LIKE 'INSERT INTO game_coin_exchange_receipts%')",
                ).bind(blocker).fetch_one(&h.pool).await?;
                if blocked {
                    return Ok::<(), sqlx::Error>(());
                }
            }
        };
        {
            let tick = owner.tick_magic_converter(session);
            tokio::pin!(tick);
            tokio::select! {
                result = tokio::time::timeout(Duration::from_secs(5), wait_blocked) => result??,
                finished = &mut tick => return Err(format!("tick completed before receipt contention: {finished}").into()),
            }
            // The commit can finish, but the owner cannot acknowledge it by
            // advancing its clock serial until this guard is released.
            let clock = clocks.lock().await;
            lock.commit().await?;
            let wait_committed = async {
                loop {
                    if magic_receipts(&h).await? == 1 {
                        return Ok::<(), Box<dyn std::error::Error>>(());
                    }
                }
            };
            tokio::select! {
                result = tokio::time::timeout(Duration::from_secs(5), wait_committed) => result??,
                finished = &mut tick => return Err(format!("tick completed before lost acknowledgement: {finished}").into()),
            }
            assert_eq!(clock.get(&session).ok_or("converter clock")?.serial, 0);
            // Drop the in-flight tick and discard its completion before reconnecting.
        }
        let spent = carried(&h).await?;
        assert_eq!(spent, [99, 1, 499]);
        super::maintain_ready(owner.root).await?;
        assert_eq!(
            owner
                .lose_control_for_cause(admitted, Duration::ZERO, None)
                .await,
            ControlLossResult::Recorded,
        );
        let token = super::house_transfer_fixtures::RecoverySource::token(92)?;
        let resumed = super::house_transfer_fixtures::resume_same_session(
            &owner,
            session,
            &token,
            92,
            admitted.continuity.selected_capabilities.as_slice(),
        )
        .await?;
        assert!(
            resumed.continuity.connection_generation > admitted.continuity.connection_generation
        );
        assert!(
            owner
                .use_coin_converter(
                    deps.actor,
                    UseCommand {
                        command_id: 2,
                        ..command
                    },
                    ItemKey::Instance(id(71)),
                    ItemKey::Instance(id(73)),
                )
                .await
                .map_err(|()| "uncertain stale converter command")?
                .is_none()
        );
        assert!(owner.tick_magic_converter(resumed.game_session_id).await);
        assert_eq!(carried(&h).await?, spent);
        assert_eq!(magic_receipts(&h).await?, 1);
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}

async fn magic_receipts(h: &Harness) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT count(*) FROM game_coin_exchange_receipts WHERE converter_kind=2 AND result=1",
    )
    .fetch_one(&h.pool)
    .await?)
}

async fn carried(h: &Harness) -> TestResult<[i64; 3]> {
    let character = id(41);
    let quantity = |key: &'static str| {
        sqlx::query_scalar::<_, i64>(
        "SELECT coalesce(sum(i.quantity),0)::bigint FROM game_item_container_entries e JOIN game_item_instances i USING(item_instance_id)
         WHERE e.character_id=encode($1,'hex')::uuid AND i.lifecycle=1 AND i.definition_production_key=$2",
    ).bind(character.as_slice()).bind(key).fetch_one(&h.pool)
    };
    let charges = sqlx::query_scalar::<_, i32>(
        "SELECT charges FROM game_item_timed_states WHERE item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(id(71).as_slice())
    .fetch_one(&h.pool)
    .await?;
    Ok([
        quantity(GOLD).await?,
        quantity(PLATINUM).await?,
        i64::from(charges),
    ])
}
