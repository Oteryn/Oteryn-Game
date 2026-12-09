use oteryn_client::play::{play_channel, run_session};
use oteryn_protocol_oteryn as wire;
use oteryn_session::{
    Admission, CharacterInventory, ItemEntry, Recovery, Session, read_frame, write_frame,
};
use std::time::Duration;
use tokio::io::DuplexStream;
use wire::actor_spell::{self, ActorVitals};
use wire::item_view;
use wire::world_object::{self, MapUseTarget, UseDisposition, UseTarget};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error + Send + Sync>>;
const CAPS: &[u32] = &[4, 6, 11, 12, 15, 18, 39, 593];
const DEADLINE: Duration = Duration::from_secs(5);

#[test]
fn i14_refill_after_reconnect_keeps_inventory_vitals_and_cask_charges_in_agreement() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(scenario())
        })?
        .join()
        .map_err(|_| "I14 native client scenario panicked")?
}

fn id(value: u8) -> [u8; 16] {
    let mut bytes = [value; 16];
    bytes[6] = 0x70;
    bytes[8] = 0x80;
    bytes
}

fn item(handle: u64, definition: u32, count: u32) -> TestResult<ItemEntry> {
    Ok(ItemEntry {
        handle: handle.try_into()?,
        appearance_id: 0,
        item_definition_ref: definition.try_into()?,
        count: count.try_into()?,
        sub_type: 0,
    })
}

async fn snapshot(
    peer: &mut DuplexStream,
    generation: u64,
    sequence: u64,
    revision: u64,
    inventory: &CharacterInventory,
    vitals: &ActorVitals,
) -> TestResult {
    use wire::world_spatial_entities as entities;
    let position = wire::world_spatial::ActorPosition {
        x: 100,
        y: 200,
        floor: 0,
    };
    let identity = id(4);
    let spatial = entities::encode_world_spatial_entities_snapshot_with_item_handles(
        &entities::WorldSpatialEntitiesSnapshot {
            content_generation: [0x11; 32],
            actor_position: position,
            own_identity: identity,
            entities: vec![entities::WorldSpatialEntity {
                motion: None,
                display_name: None,
                kind: entities::EntityKind::Player,
                entity: entities::EntityRef {
                    identity,
                    generation: 1,
                },
                position,
                detail: entities::EntityDetail::Actor {
                    direction: wire::world_spatial::StepDirection::South,
                    appearance_ref: 1,
                    health_percent: u8::try_from(vitals.health * 100 / vitals.max_health)?,
                },
            }],
        },
    )
    .map_err(|e| format!("{e:?}"))?;
    let overlay =
        world_object::encode_world_object_overlay_snapshot(&[]).map_err(|e| format!("{e:?}"))?;
    let inventory = item_view::encode_character_inventory_with_equip_drop(inventory, true)
        .map_err(|e| format!("{e:?}"))?;
    let vitals = actor_spell::encode_actor_vitals(vitals).map_err(|e| format!("{e:?}"))?;
    let open_container = item_view::encode_open_container(&item_view::OpenContainer::default())
        .map_err(|e| format!("{e:?}"))?;
    let map = wire::world_map::encode_world_map_snapshot(&wire::world_map::WorldMapViewSnapshot {
        header: wire::world_map::MapViewHeader {
            content_generation: [0x11; 32],
            bundle_digest: [0x22; 32],
            reset_epoch: 0,
            origin: position,
            first_visible_floor: 0,
        },
        tiles: Vec::new(),
    })
    .map_err(|e| format!("{e:?}"))?;
    let domains = [
        (
            1,
            entities::SNAPSHOT_TYPE_WORLD_SPATIAL_ENTITIES_V2,
            spatial,
        ),
        (2, 1, overlay),
        (3, 1, vitals),
        (9, 1, inventory),
        (11, 1, open_container),
        (17, 1, map),
    ];
    let domains = domains
        .iter()
        .map(|(id, snapshot_type, payload)| wire::DomainSnapshot {
            domain_id: *id,
            revision,
            snapshot_type: *snapshot_type,
            payload,
        })
        .collect::<Vec<_>>();
    for frame in wire::encode_single_chunk_snapshot(generation, sequence, sequence, &domains)? {
        write_frame(peer, &frame).await?;
    }
    Ok(())
}

async fn scenario() -> TestResult {
    let session_id = wire::GameSessionId::decode(&id(1))?;
    let backpack = item(1, 2854, 1)?;
    let potion = item(2, 266, 1)?;
    let keg = item(3, 25903, 1)?;
    let flask = item(4, 285, 1)?;
    let refill = item(5, 266, 1)?;
    let inventory = |entries| CharacterInventory {
        main_backpack: Some(backpack),
        entries,
        ..CharacterInventory::default()
    };
    let before = inventory(vec![potion, keg]);
    let after_drink = inventory(vec![keg, flask]);
    let after_refill = inventory(vec![keg, refill]);
    let wounded = ActorVitals {
        health: 100,
        max_health: 500,
        mana: 40,
        max_mana: 50,
        ..ActorVitals::default()
    };
    let healed = ActorVitals {
        health: 225,
        ..wounded
    };

    let (client, mut peer) = tokio::io::duplex(64 * 1024);
    let serve_potion = async {
        let _ = read_frame(&mut peer).await?;
        write_frame(
            &mut peer,
            &wire::encode_server_accepted(&wire::ServerAcceptedValue {
                game_session_id: session_id,
                world_id: wire::WorldId::decode(&id(2))?,
                channel_id: wire::ChannelId::decode(&id(3))?,
                connection_generation: 1,
                current_server_sequence: 0,
                next_command_id: 1,
                schema_revision: 1,
                selected_capabilities: CAPS,
            })?,
        )
        .await?;
        snapshot(&mut peer, 1, 1, 1, &before, &wounded).await?;
        let request = read_frame(&mut peer).await?;
        let command = wire::decode_wire_envelope(&request)?.client_command(1)?;
        assert_eq!(command.command_id, 1);
        assert_eq!(command.command_type, world_object::COMMAND_TYPE_USE_INTENT);
        assert_eq!(
            command.payload,
            world_object::encode_use_item_intent(potion.handle)
        );
        let vitals = actor_spell::encode_actor_vitals(&healed).map_err(|e| format!("{e:?}"))?;
        let items = item_view::encode_character_inventory_with_equip_drop(&after_drink, true)
            .map_err(|e| format!("{e:?}"))?;
        for (sequence, domain, payload) in [(2, 3, vitals), (3, 9, items)] {
            write_frame(
                &mut peer,
                &wire::encode_state_delta(1, sequence, domain, 1, 2, 1, &payload)?,
            )
            .await?;
        }
        write_frame(
            &mut peer,
            &wire::encode_command_result(1, 4, 1, wire::CommandStatus::Accepted, &[8, 1, 24, 1])?,
        )
        .await?;
        Ok::<_, Box<dyn std::error::Error + Send + Sync>>(())
    };
    let drink = async {
        let mut session = Session::admit(
            client,
            Admission {
                schema_revision: 1,
                character_id: wire::CharacterId::decode(&id(4))?,
                admission_material: b"i14-admission",
                client_build_id: "i14-client-test",
                supported_capabilities: CAPS,
                deadline: DEADLINE,
                appearance_items: None,
            },
        )
        .await?;
        assert_eq!(
            session.use_item(potion.handle).await?.disposition,
            UseDisposition::Committed
        );
        assert_eq!(session.actor_vitals(), Some(&healed));
        assert_eq!(session.inventory(), Some(&after_drink));
        Ok::<_, Box<dyn std::error::Error + Send + Sync>>(session.disconnect())
    };
    let (served, recovery) = tokio::join!(serve_potion, drink);
    let recovery =
        recovery.map_err(|error| format!("potion transport: client={error:?}, peer={served:?}"))?;
    served?;

    let (client, mut peer) = tokio::io::duplex(64 * 1024);
    let resume_peer = async {
        let request = read_frame(&mut peer).await?;
        let envelope = wire::decode_wire_envelope(&request)?;
        let resume = envelope.client_resume()?;
        assert_eq!(resume.game_session_id, session_id);
        assert_eq!(resume.last_applied_server_sequence, 4);
        write_frame(
            &mut peer,
            &wire::encode_server_resume_accepted(&wire::ServerResumeAcceptedValue {
                game_session_id: session_id,
                connection_generation: 2,
                current_server_sequence: 5,
                next_command_id: 2,
                schema_revision: 1,
                selected_capabilities: CAPS,
            })?,
        )
        .await?;
        snapshot(&mut peer, 2, 5, 2, &after_drink, &healed).await
    };
    let (served, resumed) = tokio::join!(
        resume_peer,
        Session::resume(
            client,
            recovery,
            Recovery {
                reconnect_material: b"i14-reconnect",
                schema_revision: 1,
                client_build_id: "i14-client-test",
                deadline: DEADLINE,
                appearance_items: None,
            }
        )
    );
    let resumed = resumed
        .map_err(|error| format!("replacement transport: client={error:?}, peer={served:?}"))?;
    served?;
    let (link, commands, outbox) = play_channel();
    let session_task = tokio::spawn(run_session(resumed, commands, outbox));
    tokio::time::timeout(DEADLINE, async {
        while link.inventory_panel().inventory.is_none() {
            tokio::task::yield_now().await;
        }
    })
    .await?;
    assert_eq!(link.inventory_panel().inventory, Some(after_drink));
    assert_eq!(link.actor_vitals(), Some(healed));

    assert!(link.inventory_select(flask.handle));
    assert!(link.inventory_use_with());
    assert!(link.inventory_select(keg.handle));
    assert!(link.inventory_use_with());
    let request = tokio::time::timeout(DEADLINE, read_frame(&mut peer)).await??;
    let command = wire::decode_wire_envelope(&request)?.client_command(2)?;
    assert_eq!(command.command_id, 2);
    assert_eq!(command.command_type, world_object::COMMAND_TYPE_USE_INTENT);
    let intent = world_object::decode_use_intent_target(CAPS, command.payload)
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(intent.target, UseTarget::Item(flask.handle));
    assert_eq!(
        intent.use_with_map_item,
        Some(MapUseTarget::Item(keg.handle))
    );

    let items = item_view::encode_character_inventory_with_equip_drop(&after_refill, true)
        .map_err(|e| format!("{e:?}"))?;
    write_frame(
        &mut peer,
        &wire::encode_state_delta(2, 6, 9, 2, 3, 1, &items)?,
    )
    .await?;
    write_frame(
        &mut peer,
        &wire::encode_command_result(2, 7, 2, wire::CommandStatus::Accepted, &[8, 1])?,
    )
    .await?;
    tokio::time::timeout(DEADLINE, async {
        while link.inventory_panel().inventory.as_ref() != Some(&after_refill) {
            tokio::task::yield_now().await;
        }
    })
    .await?;
    assert_eq!(link.actor_vitals(), Some(healed));

    link.timed_item_inspect(keg.handle);
    let request = tokio::time::timeout(DEADLINE, read_frame(&mut peer)).await??;
    let command = wire::decode_wire_envelope(&request)?.client_command(2)?;
    assert_eq!(
        command.command_type,
        wire::timed_item::COMMAND_TYPE_TIMED_ITEM_INTENT
    );
    let inspection = wire::timed_item::decode_timed_item_intent(command.payload)
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(inspection.target, keg.handle);
    assert_eq!(inspection.action, wire::timed_item::TimedAction::Inspect);
    let charges = wire::timed_item::encode_timed_item_result(wire::timed_item::TimedItemResult {
        disposition: wire::timed_item::TimedDisposition::Ok,
        revision: 1,
        charges: Some(499),
        remaining_ms: None,
        retired: false,
        fee_gold: 0,
    })
    .map_err(|e| format!("{e:?}"))?;
    write_frame(
        &mut peer,
        &wire::encode_command_result(
            2,
            8,
            command.command_id,
            wire::CommandStatus::Accepted,
            &charges,
        )?,
    )
    .await?;
    tokio::time::timeout(DEADLINE, async {
        while link.timed_item_panel().summary.is_empty() {
            tokio::task::yield_now().await;
        }
    })
    .await?;
    assert!(
        link.timed_item_panel()
            .summary
            .contains("Charges Some(499)")
    );
    assert_eq!(link.actor_vitals(), Some(healed));
    assert_eq!(link.inventory_panel().inventory, Some(after_refill));
    drop(peer);
    tokio::time::timeout(DEADLINE, session_task).await??;
    Ok(())
}
