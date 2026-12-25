use super::autowalk_fixtures::at;
use super::creature_push_fixtures::{bundle, prepare, push, reference, spawn};
use super::fixture::{Harness, debug, join_two, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::foundation::ChannelContentPin;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    FirstEntryOutcome, FreshAdmissionAuthority, IDLE_LIVENESS, serve_admitted,
};
use crate::map::boot::{BootPins, boot};
use crate::map::overlay::TilePos;
use oteryn_protocol_oteryn::creature_push::{CAPABILITY_CREATURE_PUSH_V1, CreaturePushDisposition};
use oteryn_protocol_oteryn::item_view::CAPABILITY_ITEM_VIEW_MOVE_V1;
use oteryn_protocol_oteryn::world_spatial::CAPABILITY_PACED_MOVEMENT_V1;
use oteryn_protocol_oteryn::world_spatial_entities::CAPABILITY_WORLD_SPATIAL_ENTITIES;
use tokio::io::AsyncWriteExt;

#[test]
fn creature_push_dispatch_waits_before_moving_adjacent_target_on_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| scenario().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "creature push delay worker failed")??;
    Ok(())
}

fn scenario() -> TestResult {
    run(async |admin| {
        let h =
            Harness::create_with_admission_seed(admin, "creature_push_delay", true, false).await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let defaults = Dependencies::new()?;
        let world_id = defaults.admitted.world_id;
        let channel_id = defaults.admitted.channel_id;
        let (controller, pin) =
            super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                world_id,
                "content-1",
            )?;
        let active = controller.active().ok_or("active generation")?;
        let (bytes, pins) = bundle(None)?;
        let base = crate::map::load(&bytes, &pins).map_err(debug)?;
        let start = at(2, 2);
        let world = boot(
            &bytes,
            &BootPins {
                map_revision: crate::map::overlay::map_revision(&base),
                bundle: pins,
                start: TilePos {
                    x: 2,
                    y: 2,
                    floor: -7,
                },
            },
            world_id,
            channel_id,
            // The fixture palette's synthetic Item ids, as in the other push journeys.
            |key| {
                Some(crate::map::facts::ItemDefinition {
                    reference: std::num::NonZeroU32::new(match key {
                        "oteryn:item.tibia.i3944" => 4,
                        "oteryn:item.tibia.i3945" => 5,
                        "oteryn:item.tibia.i12368" => 6,
                        "oteryn:item.tibia.i12369" => 7,
                        _ => return None,
                    })?,
                    solid: Some(false),
                    blocks_projectile: false,
                    pickupable: false,
                    door: false,
                })
            },
        )
        .map_err(debug)?;
        let room = pin.qualified_room().clone();
        let cells = world.movement_cells(room.movement_cells()).map_err(debug)?;
        let combat_room = room
            .bundle_view(
                cells.clone(),
                pin.frame_binding().digest(),
                world.map_revision_digest(),
                crate::content::NativeEntryStart {
                    x: start.x,
                    y: start.y,
                    floor: start.floor,
                },
            )
            .ok_or("push room")?;
        let deps = Dependencies::with_content(
            ChannelContentPin::from_activation(
                world_id,
                1,
                active.identity().server_artifact_digest(),
                active.identity().client_artifact_digest(),
                pin.frame_binding().digest(),
                world.map_revision_digest(),
                (start.x, start.y, start.floor),
            ),
            room,
            crate::spell::cast::v1_spell_book().map_err(debug)?,
        )?;
        let current =
            crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
                .current_session_at(deps.admitted.game_session_id)
                .await?
                .0;
        {
            let mut runtime = deps.runtime.lock().await;
            runtime
                .bind_attacker_lease(
                    deps.actor,
                    deps.admitted.game_session_id,
                    current.current_character_lease(),
                )
                .map_err(debug)?;
            runtime
                .initialize_pinned_test_position(deps.actor, start)
                .map_err(debug)?;
        }
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = Some(active);
        owner.movement_cells = (&cells).into();
        owner.rooms = crate::gameplay_transport::SeamRooms::new(None, Some(&combat_room));
        let mut admitted = deps.admitted;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.continuity.selected_capabilities = SelectedCapabilities::select(
            owner.offered_capabilities(),
            &[
                CAPABILITY_ITEM_VIEW_MOVE_V1,
                CAPABILITY_WORLD_SPATIAL_ENTITIES,
                CAPABILITY_PACED_MOVEMENT_V1,
                CAPABILITY_CREATURE_PUSH_V1,
            ],
        )
        .ok_or("push selection")?;
        let (mut server, mut client) = tokio::io::duplex(1 << 20);
        let driving = async {
            prepare(&mut client, &owner).await?;
            let troll = spawn(&owner, "oteryn:creature.troll", at(3, 2)).await?;
            let target = reference(&owner, troll).await?;
            let started = tokio::time::Instant::now();
            assert_eq!(
                push(&mut client, 1, target, at(4, 2)).await?,
                CreaturePushDisposition::Moved as u8
            );
            // The push contract uses the existing one-second delay.
            assert!(started.elapsed() >= std::time::Duration::from_secs(1));
            assert_eq!(
                owner
                    .runtime
                    .lock()
                    .await
                    .read_actor_position(troll)
                    .map_err(debug)?
                    .position(),
                at(4, 2)
            );
            client.shutdown().await?;
            TestResult::Ok(())
        };
        let serving = async {
            let result = serve_admitted(&mut server, admitted, &owner, IDLE_LIVENESS).await;
            drop(server);
            result
        };
        let (_, result) = tokio::time::timeout(
            std::time::Duration::from_secs(30),
            join_two(serving, driving),
        )
        .await?;
        result?;
        eprintln!("CREATURE_PUSH_DELAY POSTGRES_CASE_COMPLETED");
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}
