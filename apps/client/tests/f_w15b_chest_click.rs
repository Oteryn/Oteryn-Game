use oteryn_client::play::{PlayLink, PlayView, play_channel, run_session};
use oteryn_client_runtime::world_interaction::Action;
use oteryn_renderer::TileCoord;
use oteryn_session::test_support::wire::{
    self, DomainSnapshot, item_view, quest_log, world_map, world_object, world_spatial_entities,
};
use oteryn_session::{
    Admission, CharacterInventory, CommandStatus, ItemEntry, Session, read_frame, write_frame,
};
use std::time::Duration;
use tokio::io::DuplexStream;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

const CAPS: &[u32] = &[4, 6, 11, 16, 18, 66, 594];
const OWN: wire::world_spatial::ActorPosition = wire::world_spatial::ActorPosition {
    x: 100,
    y: 200,
    floor: 0,
};
const CHEST: wire::world_spatial::ActorPosition =
    wire::world_spatial::ActorPosition { y: 201, ..OWN };
const DIGEST: [u8; 32] = [3; 32];
const REWARD_RESULT: &[u8] = &[8, 1, 34, 16, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7];

#[test]
fn clicking_a_chest_projects_one_reward_and_quest_credit_after_replayed_reply() -> TestResult {
    run(true)
}

#[test]
fn clicking_a_chest_with_no_room_shows_reason_and_keeps_inventory() -> TestResult {
    run(false)
}

fn run(room: bool) -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async {
                    tokio::time::timeout(Duration::from_secs(15), scenario(room)).await?
                })
        })?
        .join()
        .map_err(|_| "quest chest client thread panicked")?
}

async fn scenario(room: bool) -> TestResult {
    let (transport, mut peer) = tokio::io::duplex(64 * 1024);
    let (done, finished) = tokio::sync::oneshot::channel();
    let server = async {
        admit(&mut peer).await?;
        expect_use(&mut peer, 1).await?;
        if room {
            let inventory =
                item_view::encode_character_inventory(&inventory(true)?).map_err(debug)?;
            let journal = quest_log::encode_quest_log(&journal(true)).map_err(debug)?;
            write_frame(
                &mut peer,
                &wire::encode_state_delta(1, 1, 9, 1, 2, 1, &inventory)?,
            )
            .await?;
            write_frame(
                &mut peer,
                &wire::encode_state_delta(1, 2, 16, 0, 1, 1, &journal)?,
            )
            .await?;
            write_frame(
                &mut peer,
                &wire::encode_command_result(1, 3, 1, CommandStatus::Accepted, REWARD_RESULT)?,
            )
            .await?;
            expect_use(&mut peer, 2).await?;
            write_frame(
                &mut peer,
                &wire::encode_command_result(
                    1,
                    4,
                    1,
                    CommandStatus::DuplicateReplay,
                    REWARD_RESULT,
                )?,
            )
            .await?;
            write_frame(
                &mut peer,
                &wire::encode_command_result(1, 5, 2, CommandStatus::Accepted, &[8, 2])?,
            )
            .await?;
        } else {
            let mut payload = world_object::encode_use_result(world_object::UseDisposition::NoRoom)
                .map_err(debug)?;
            wire::refusal_detail::append_refusal_detail(
                &mut payload,
                CAPS,
                Some(wire::refusal_detail::RefusalDetail::NotEnoughRoom),
            );
            write_frame(
                &mut peer,
                &wire::encode_command_result(1, 1, 1, CommandStatus::Accepted, &payload)?,
            )
            .await?;
        }
        finished.await?;
        Ok::<_, Box<dyn std::error::Error + Send + Sync>>(())
    };
    let client = async {
        let session = Session::admit(
            transport,
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: wire::CharacterId::decode(&id(4))?,
                admission_material: b"grant",
                client_build_id: "w15b-client-chest",
                supported_capabilities: CAPS,
                deadline: Duration::from_secs(3),
            },
        )
        .await?;
        let (link, commands, outbox) = play_channel();
        let app = run_session(session, commands, outbox);
        let drive = async {
            let mut view =
                PlayView::new(TileCoord::new(OWN.x, OWN.y), OWN.floor, &[]).map_err(debug)?;
            let cell = TileCoord::new(CHEST.x, CHEST.y);
            let menu = loop {
                view.tick(&link).map_err(debug)?;
                if let Some(menu) = view.world_context(cell, &link) {
                    break menu;
                }
                tokio::task::yield_now().await;
            };
            let before = link.inventory_panel().rows();
            assert_eq!(before, inventory_rows(false)?);
            assert!(view.world_context_choose(&link, &menu, Action::Use));
            let first = feedback(&link).await;
            if room {
                assert_eq!(first, "You found a reward.");
                let menu = view
                    .world_context(cell, &link)
                    .ok_or("same chest still visible")?;
                assert!(view.world_context_choose(&link, &menu, Action::Use));
                assert_eq!(feedback(&link).await, "Use: nothing to use here");
                assert_eq!(link.inventory_panel().rows(), inventory_rows(true)?);
                assert_eq!(link.quest_panel().state.log.view, journal(true).view);
            } else {
                assert_eq!(first, "There is not enough room.");
                assert_eq!(link.inventory_panel().rows(), before);
                assert_eq!(link.quest_panel().state.log.view, None);
            }
            done.send(())
                .map_err(|_| "fixture peer ended before projection")?;
            Ok(())
        };
        tokio::pin!(app);
        tokio::select! {
            result = drive => result,
            () = &mut app => Err("client session exited before its projection".into()),
        }
    };
    tokio::try_join!(server, client)?;
    Ok(())
}

async fn feedback(link: &PlayLink) -> String {
    loop {
        if let Some(text) = link.world_context_feedback()
            && text != "Waiting for server"
        {
            return text;
        }
        tokio::task::yield_now().await;
    }
}

fn inventory_rows(claimed: bool) -> TestResult<Vec<ItemEntry>> {
    let snapshot = inventory(claimed)?;
    Ok(snapshot
        .main_backpack
        .into_iter()
        .chain(snapshot.entries)
        .collect())
}

async fn admit(peer: &mut DuplexStream) -> TestResult {
    read_frame(peer).await?;
    write_frame(
        peer,
        &wire::encode_server_accepted(&wire::ServerAcceptedValue {
            game_session_id: wire::GameSessionId::decode(&id(1))?,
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
    use world_spatial_entities::*;
    let spatial = encode_world_spatial_entities_snapshot_with_fields(
        &WorldSpatialEntitiesSnapshot {
            content_generation: [17; 32],
            actor_position: OWN,
            own_identity: id(5),
            entities: vec![WorldSpatialEntity {
                motion: None,
                display_name: None,
                entity: EntityRef {
                    identity: id(5),
                    generation: 1,
                },
                kind: EntityKind::Player,
                position: OWN,
                detail: EntityDetail::Actor {
                    direction: wire::world_spatial::StepDirection::South,
                    appearance_ref: 0,
                    health_percent: 100,
                },
            }],
        },
        EntityFields::selected(CAPS),
        &EntityLights::new(),
    )
    .map_err(debug)?;
    let map = world_map::encode_world_map_snapshot(&world_map::WorldMapViewSnapshot {
        header: world_map::MapViewHeader {
            origin: OWN,
            first_visible_floor: OWN.floor,
            content_generation: [17; 32],
            bundle_digest: DIGEST,
            reset_epoch: 1,
        },
        tiles: vec![world_map::MapTile {
            position: CHEST,
            more: false,
            ground_speed: 0,
            items: vec![world_map::MapItem {
                definition: world_map::MapDefinition::Item(2474.try_into()?),
                count: 1,
                sub_type: 0,
                appearance_id: 2474,
                origin: world_map::MapOrigin::BaseOrdinal {
                    ordinal: 1,
                    object_revision: 0,
                },
            }],
        }],
    })
    .map_err(debug)?;
    let bag = item_view::encode_character_inventory(&inventory(false)?).map_err(debug)?;
    let snapshots = [
        (1, 1, 2, spatial.as_slice()),
        (9, 1, 1, &bag),
        (16, 0, 1, &[]),
        (17, 1, 1, &map),
    ]
    .map(
        |(domain_id, revision, snapshot_type, payload)| DomainSnapshot {
            domain_id,
            revision,
            snapshot_type,
            payload,
        },
    );
    for frame in wire::encode_single_chunk_snapshot(1, 1, 0, &snapshots)? {
        write_frame(peer, &frame).await?;
    }
    Ok(())
}

async fn expect_use(peer: &mut DuplexStream, id: u64) -> TestResult {
    let bytes = read_frame(peer).await?;
    let envelope = wire::decode_wire_envelope(&bytes)?;
    let command = envelope.client_command(1)?;
    assert_eq!((command.command_id, command.command_type), (id, 2));
    let target = world_object::decode_use_intent(command.payload).map_err(debug)?;
    let mut placement = DIGEST.to_vec();
    placement.extend([0, 0, 0, 100, 0, 201, 0, 1]);
    assert_eq!(
        target,
        world_object::WorldObjectTarget {
            placement,
            expected_revision: 0
        }
    );
    Ok(())
}

fn inventory(claimed: bool) -> TestResult<CharacterInventory> {
    let mut entries = vec![item(2, 3031, 20)?];
    if claimed {
        entries.push(item(3, 3271, 1)?);
    }
    Ok(CharacterInventory {
        main_backpack: Some(item(1, 2854, 1)?),
        entries,
        equipment: Vec::new(),
    })
}

fn item(handle: u64, definition: u32, count: u32) -> TestResult<ItemEntry> {
    Ok(ItemEntry {
        appearance_id: 0,
        handle: handle.try_into()?,
        item_definition_ref: definition.try_into()?,
        count: count.try_into()?,
        sub_type: 0,
    })
}

fn journal(claimed: bool) -> quest_log::QuestLog {
    quest_log::QuestLog {
        view: claimed.then_some(quest_log::QuestLogView::List(vec![
            quest_log::QuestListEntry {
                quest_index: 8,
                completed: true,
            },
        ])),
        ..Default::default()
    }
}

fn id(value: u8) -> [u8; 16] {
    let mut bytes = [value; 16];
    bytes[6] = 0x70;
    bytes[8] = 0x80;
    bytes
}

fn debug(error: impl std::fmt::Debug) -> Box<dyn std::error::Error + Send + Sync> {
    format!("{error:?}").into()
}
