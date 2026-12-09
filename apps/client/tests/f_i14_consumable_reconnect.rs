use oteryn_client::play::{play_channel, run_session};
use oteryn_protocol_oteryn as wire;
use oteryn_session::{
    Admission, CharacterInventory, ItemEntry, Recovery, Session, read_frame, write_frame,
};
use std::time::Duration;
use tokio::io::DuplexStream;
use wire::actor_spell::ActorVitals;
use wire::item_view;
use wire::world_object::{self, MapUseTarget, UseDisposition, UseTarget};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error + Send + Sync>>;
const CAPS: &[u32] = &[4, 6, 11, 12, 15, 18, 39, 593];
const DEADLINE: Duration = Duration::from_secs(5);

// Native PostgreSQL-backed dispatch capture from
// f_i14_potions::i14_server_wire_records_potion_vitals_flask_return_and_keg_charges.
// Admission, resume and envelope sequence numbers are supplied by the replay peer.
const INVENTORY_BEFORE: &[u8] = &[
    10, 8, 8, 1, 16, 239, 128, 1, 24, 1, 18, 7, 8, 2, 16, 206, 114, 24, 1, 18, 7, 8, 3, 16, 170,
    117, 24, 1,
];
const VITALS_BEFORE: &[u8] = &[8, 100, 16, 232, 7, 32, 90, 40, 100];
const DRINK_REPLY: &[u8] = &[8, 1, 24, 1];
const DRINK_INVENTORY: &[u8] = &[
    10, 8, 8, 1, 16, 239, 128, 1, 24, 1, 18, 8, 8, 4, 16, 196, 128, 1, 24, 1, 18, 7, 8, 2, 16, 206,
    114, 24, 1,
];
const DRINK_VITALS: &[u8] = &[8, 139, 2, 16, 232, 7, 32, 90, 40, 100];
const REFILL_REPLY: &[u8] = &[8, 1];
const REFILL_INVENTORY: &[u8] = &[
    10, 8, 8, 1, 16, 239, 128, 1, 24, 1, 18, 7, 8, 5, 16, 170, 117, 24, 1, 18, 7, 8, 2, 16, 206,
    114, 24, 1,
];
const CHARGES_REPLY: &[u8] = &[8, 1, 16, 1, 24, 243, 3, 40, 0, 48, 0];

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
    inventory: &[u8],
    vitals: &[u8],
    health_percent: u8,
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
                    health_percent,
                },
            }],
        },
    )
    .map_err(|e| format!("{e:?}"))?;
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
            spatial.as_slice(),
        ),
        (3, 1, vitals),
        (9, 1, inventory),
        (11, 1, open_container.as_slice()),
        (17, 1, map.as_slice()),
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
    let backpack = item(1, 16_495, 1)?;
    let keg = item(2, 15_018, 1)?;
    let potion = item(3, 14_670, 1)?;
    let flask = item(4, 16_452, 1)?;
    let refill = item(5, 14_670, 1)?;
    let inventory = |entries| CharacterInventory {
        main_backpack: Some(backpack),
        entries,
        ..CharacterInventory::default()
    };
    let before = inventory(vec![keg, potion]);
    let after_drink = inventory(vec![flask, keg]);
    let after_refill = inventory(vec![refill, keg]);
    let wounded = ActorVitals {
        health: 100,
        max_health: 1_000,
        max_mana: 90,
        soul: 100,
        ..ActorVitals::default()
    };
    let healed = ActorVitals {
        health: 267,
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
        snapshot(&mut peer, 1, 1, 1, INVENTORY_BEFORE, VITALS_BEFORE, 10).await?;
        let request = read_frame(&mut peer).await?;
        let command = wire::decode_wire_envelope(&request)?.client_command(1)?;
        assert_eq!(command.command_id, 1);
        assert_eq!(command.command_type, world_object::COMMAND_TYPE_USE_INTENT);
        assert_eq!(
            command.payload,
            world_object::encode_use_item_intent(potion.handle)
        );
        write_frame(
            &mut peer,
            &wire::encode_command_result(1, 2, 1, wire::CommandStatus::Accepted, DRINK_REPLY)?,
        )
        .await?;
        for (sequence, domain, payload) in [(3, 9, DRINK_INVENTORY), (4, 3, DRINK_VITALS)] {
            write_frame(
                &mut peer,
                &wire::encode_state_delta(1, sequence, domain, 1, 2, 1, payload)?,
            )
            .await?;
        }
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
        assert_eq!(session.inventory(), Some(&before));
        assert_eq!(session.actor_vitals(), Some(&wounded));
        let outcome = session.use_item(potion.handle).await?;
        assert_eq!(outcome.disposition, UseDisposition::Committed);
        tokio::time::timeout(DEADLINE, async {
            while session.actor_vitals() == Some(&wounded) || session.inventory() == Some(&before) {
                session.wait_for_events(DEADLINE).await?;
            }
            Ok::<(), oteryn_session::SessionError>(())
        })
        .await??;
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
        snapshot(&mut peer, 2, 5, 2, DRINK_INVENTORY, DRINK_VITALS, 26).await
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

    write_frame(
        &mut peer,
        &wire::encode_command_result(2, 6, 2, wire::CommandStatus::Accepted, REFILL_REPLY)?,
    )
    .await?;
    write_frame(
        &mut peer,
        &wire::encode_state_delta(2, 7, 9, 2, 3, 1, REFILL_INVENTORY)?,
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
    write_frame(
        &mut peer,
        &wire::encode_command_result(
            2,
            8,
            command.command_id,
            wire::CommandStatus::Accepted,
            CHARGES_REPLY,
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
