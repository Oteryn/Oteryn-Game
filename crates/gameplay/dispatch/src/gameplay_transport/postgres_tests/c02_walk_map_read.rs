use super::autowalk_fixtures::at;
use super::creature_push_fixtures::{bundle, spawn};
use super::death_ml_loss_composed_fixtures::production_generation_with_pin;
use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::content::{NativeEntryStart, channel_content_pin::ChannelContentPin};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    ConnectionEnd, FirstEntryOutcome, FreshAdmissionAuthority, IDLE_LIVENESS, serve_admitted,
};
use crate::gameplay_transport::tcp_tls::{read_frame, write_frame};
use crate::map::boot::{BootPins, boot};
use crate::map::overlay::TilePos;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_protocol_oteryn::{
    MessageType, ServerAcceptedValue, decode_wire_envelope, encode_server_accepted, item_view,
    world_map,
    world_spatial::{StepDirection, StepDisposition},
    world_spatial_entities,
};
use std::time::Duration;

#[test]
fn c02_walk_map_read_failure_preserves_connection_and_next_step_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("c02-walk-map-read", || {
        run(async |admin| {
            let h = Harness::create_with_admission_seed(admin, "c02_walk_map_read", true, false)
                .await?;
            let result = walk(&h).await;
            h.cleanup().await?;
            result
        })
    })
}

async fn walk(h: &Harness) -> TestResult {
    use crate::durability::fresh_admission::FreshAdmissionStore;
    use oteryn_dev_client::native_session as client;

    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let scope = super::fixture::fence(1)?.runtime_scope;
    let world = scope.world_id();
    let channel = scope.channel_id().ok_or("Channel scope")?;
    let (controller, pin) = production_generation_with_pin(world, "content-1")?;
    let active = controller.active().ok_or("active content")?;
    let native = active.native_gameplay().ok_or("native game data")?;
    let start = at(2, 3);
    let (bytes, pins) = bundle(None)?;
    let base = crate::map::load(&bytes, &pins).map_err(debug)?;
    let map = boot(
        &bytes,
        &BootPins {
            map_revision: crate::map::overlay::map_revision(&base),
            bundle: pins,
            start: TilePos {
                x: u16::try_from(start.x)?,
                y: u16::try_from(start.y)?,
                floor: -7,
            },
        },
        world,
        channel,
        |key| {
            let reference = std::num::NonZeroU32::new(match key {
                "oteryn:item.tibia.i3944" => 4,
                "oteryn:item.tibia.i3945" => 5,
                "oteryn:item.tibia.i12368" => 6,
                "oteryn:item.tibia.i12369" => 7,
                _ => return None,
            })?;
            Some(crate::map::facts::ItemDefinition {
                reference,
                solid: Some(false),
                blocks_projectile: false,
                pickupable: false,
                door: false,
            })
        },
    )
    .map_err(debug)?;
    let room = pin.qualified_room();
    let cells = map.movement_cells(room.movement_cells()).map_err(debug)?;
    let room = room
        .bundle_view(
            cells.clone(),
            pin.frame_binding().digest(),
            map.map_revision_digest(),
            NativeEntryStart {
                x: start.x,
                y: start.y,
                floor: start.floor,
            },
        )
        .ok_or("bundle room")?;
    let runtime_pin = ChannelContentPin::from_activation(
        world,
        1,
        active.identity().server_artifact_digest(),
        active.identity().client_artifact_digest(),
        pin.frame_binding().digest(),
        map.map_revision_digest(),
        (start.x, start.y, start.floor),
    );
    let deps = Dependencies::with_content(runtime_pin, room, native.spell_book().clone())?;
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(active);
    owner.movement_cells = (&cells).into();
    let mut admitted = deps.admitted;
    let current = FreshAdmissionStore::from_root(h.root.clone())
        .current_session_at(admitted.game_session_id)
        .await?
        .0;
    admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        owner.offered_capabilities(),
        &[
            item_view::CAPABILITY_ITEM_VIEW_MOVE_V1,
            world_spatial_entities::CAPABILITY_WORLD_SPATIAL_ENTITIES,
            world_map::CAPABILITY_WORLD_MAP_VIEW_V1,
        ],
    )
    .ok_or("walk capability selection")?;
    assert!(
        admitted
            .continuity
            .selected_capabilities
            .contains(world_map::CAPABILITY_WORLD_MAP_VIEW_V1)
    );
    {
        let mut runtime = owner.runtime.lock().await;
        runtime
            .initialize_pinned_test_position(deps.actor, start)
            .map_err(debug)?;
        runtime
            .bind_attacker_lease(
                deps.actor,
                admitted.game_session_id,
                current.current_character_lease(),
            )
            .map_err(debug)?;
        native
            .install_companion_policies(&mut runtime)
            .map_err(debug)?;
    }
    deps.initialize(&owner).await;
    let rat = spawn(&owner, "oteryn:creature.rat", at(start.x + 3, start.y)).await?;
    let rat = super::creature_push_fixtures::reference(&owner, rat).await?;
    let (mut server, stream) = tokio::io::duplex(1 << 20);
    let serving_owner = &owner;
    let serving = async move {
        let bootstrap = read_frame(&mut server).await?;
        assert_eq!(
            decode_wire_envelope(&bootstrap)?.message_type(),
            MessageType::ClientBootstrap
        );
        let accepted = encode_server_accepted(&ServerAcceptedValue {
            game_session_id: admitted.game_session_id,
            world_id: admitted.world_id,
            channel_id: admitted.channel_id,
            connection_generation: admitted.continuity.connection_generation,
            current_server_sequence: admitted.continuity.server_sequence,
            next_command_id: admitted.continuity.next_command_id,
            schema_revision: 1,
            selected_capabilities: admitted.continuity.selected_capabilities.as_slice(),
        })?;
        write_frame(&mut server, &accepted).await?;
        Ok::<_, Box<dyn std::error::Error>>(
            serve_admitted(&mut server, admitted, serving_owner, IDLE_LIVENESS).await,
        )
    };
    let driving = async {
        let mut session = client::Session::admit(
            stream,
            client::Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: oteryn_protocol_oteryn::CharacterId::decode(&id(41))?,
                admission_material: b"admitted c02 walk fixture",
                client_build_id: "c02-walk-regression",
                supported_capabilities: client::CLIENT_SUPPORTED_CAPABILITIES,
                deadline: Duration::from_secs(10),
            },
        )
        .await?;
        let rat_at = session
            .world_entities()
            .and_then(|view| view.get(&rat))
            .ok_or("visible Rat")?
            .position;
        let start = session.world_spatial().actor_position;
        assert_eq!(rat_at.x - start.x, 3);
        assert_eq!(
            session
                .world_map_snapshot()
                .ok_or("joined map")?
                .header
                .origin,
            start
        );
        // Break the actual map-only SELECT after admission has sent the base map.
        sqlx::query("ALTER TABLE game_elemental_energy_field_receipts RENAME TO temporarily_unavailable_field_receipts")
            .execute(&h.pool).await?;
        owner.states.loop_ground.invalidate();
        eprintln!("C02 walk: PostgreSQL map projection read fault armed after join");
        for distance in 1..=2 {
            let step = session.step(StepDirection::East).await.map_err(|error| {
                format!("C02 walk step {distance} lost its connection: {error:?}")
            })?;
            assert_eq!(
                step.disposition,
                StepDisposition::Moved,
                "C02 walk step {distance}"
            );
            let at = step
                .world_spatial_delta
                .ok_or("committed step visibility delta")?
                .value
                .actor_position;
            assert_eq!(
                (at.x, at.y, at.floor),
                (start.x + distance, start.y, start.floor)
            );
        }
        sqlx::query("ALTER TABLE temporarily_unavailable_field_receipts RENAME TO game_elemental_energy_field_receipts")
            .execute(&h.pool).await?;
        let destination = session.world_spatial().actor_position;
        assert_eq!(
            rat_at.x - destination.x,
            1,
            "walk reached the tile beside the Rat"
        );
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                session.service_liveness(Duration::from_millis(50)).await?;
                if session.take_events().into_iter().any(|event| match event {
                    client::SessionEvent::WorldMap(delta) => {
                        delta.value.header.origin == destination
                    }
                    client::SessionEvent::WorldMapSnapshot(snapshot) => {
                        snapshot.value.header.origin == destination
                    }
                    _ => false,
                }) {
                    return Ok::<_, Box<dyn std::error::Error>>(());
                }
            }
        })
        .await??;
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (end, ()) = tokio::try_join!(serving, driving)?;
    assert!(matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)));
    Ok(())
}
