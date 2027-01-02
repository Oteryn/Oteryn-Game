use super::*;
use oteryn_protocol_oteryn::{
    self as protocol,
    highscores_catalogue::{self as catalogue, BattlEyeEntry, BattlEyeStatus, Entry, WorldType},
    world_spatial::{ActorPosition, WorldSpatialObservation, encode_world_spatial},
};
use oteryn_session::{Admission, Session, read_frame, write_frame};
use tokio::io::{AsyncReadExt, DuplexStream};

type WireError = Box<dyn std::error::Error + Send + Sync>;

const CAPS: &[u32] = &[
    wire::CAPABILITY_HIGHSCORES_V1,
    catalogue::CAPABILITY,
    catalogue::CAPABILITY_BATTLEYE,
];

fn id(tag: u8) -> [u8; 16] {
    [1, 2, 3, 4, 5, 6, 0x70, 8, 0x80, 10, 11, 12, 13, 14, 15, tag]
}

async fn peer(mut stream: DuplexStream) -> std::result::Result<(), WireError> {
    let bootstrap = read_frame(&mut stream).await?;
    assert_eq!(
        protocol::decode_wire_envelope(&bootstrap)?
            .client_bootstrap()?
            .supported_capabilities,
        CAPS
    );
    let world = wire::WorldId::decode(&id(2))?;
    write_frame(
        &mut stream,
        &protocol::encode_server_accepted(&protocol::ServerAcceptedValue {
            game_session_id: protocol::GameSessionId::decode(&id(1))?,
            world_id: world,
            channel_id: protocol::ChannelId::decode(&id(3))?,
            connection_generation: 1,
            current_server_sequence: 0,
            next_command_id: 1,
            schema_revision: 1,
            selected_capabilities: CAPS,
        })?,
    )
    .await?;
    let spatial = encode_world_spatial(&WorldSpatialObservation {
        content_generation: [7; 32],
        actor_position: ActorPosition {
            x: 100,
            y: 100,
            floor: 7,
        },
    });
    let overlay = protocol::world_object::encode_world_object_overlay_snapshot(&[])
        .map_err(|e| format!("{e:?}"))?;
    for frame in protocol::encode_single_chunk_snapshot(
        1,
        1,
        1,
        &[
            protocol::DomainSnapshot {
                domain_id: 1,
                revision: 1,
                snapshot_type: 1,
                payload: &spatial,
            },
            protocol::DomainSnapshot {
                domain_id: 2,
                revision: 1,
                snapshot_type: 1,
                payload: &overlay,
            },
        ],
    )? {
        write_frame(&mut stream, &frame).await?;
    }

    let frame = read_frame(&mut stream).await?;
    let command = protocol::decode_wire_envelope(&frame)?.client_command(1)?;
    assert_eq!(command.command_type, catalogue::COMMAND_BATTLEYE_CATALOGUE);
    assert!(command.payload.is_empty());
    let payload = catalogue::encode_battleye_catalogue(&[BattlEyeEntry {
        entry: Entry {
            world,
            world_type: WorldType::Optional,
        },
        battleye: BattlEyeStatus::ProtectedSinceLaunch,
    }])
    .map_err(|e| format!("{e:?}"))?;
    write_frame(
        &mut stream,
        &protocol::encode_command_result(
            1,
            2,
            command.command_id,
            CommandStatus::Accepted,
            &payload,
        )?,
    )
    .await?;

    for (sequence, expected_world) in [(3, None), (4, Some(world))] {
        let frame = read_frame(&mut stream).await?;
        let command = protocol::decode_wire_envelope(&frame)?.client_command(1)?;
        assert_eq!(command.command_type, catalogue::COMMAND_QUERY);
        let (query, kind) =
            catalogue::decode_query(command.payload).map_err(|e| format!("{e:?}"))?;
        assert_eq!(
            (query.world, kind, query.page, query.snapshot_id),
            (expected_world, None, 1, 0)
        );
        let reply = wire::encode_highscores_result(&wire::HighscoresResult {
            world: Some(world),
            total_pages: None,
            own_page: None,
            category: query.category,
            snapshot_id: 7,
            computed_at: 60000,
            page: query.page,
            has_more: false,
            rows: vec![],
            own_row: None,
        })
        .map_err(|e| format!("{e:?}"))?;
        write_frame(
            &mut stream,
            &protocol::encode_command_result(
                1,
                sequence,
                command.command_id,
                CommandStatus::Accepted,
                &reply,
            )?,
        )
        .await?;
    }
    assert_eq!(stream.read(&mut [0]).await?, 0);
    Ok(())
}

#[test]
fn gap_0583_highscores_battleye_catalogue_native_world_activation() -> Result {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(scenario)
        .map_err(|e| e.to_string())?
        .join()
        .map_err(|_| "BattlEye scenario panicked".to_string())?
}

fn scenario() -> Result {
    let runtime = oteryn_client_runtime::ClientRuntime::new().map_err(|e| e.to_string())?;
    let (link, commands, outbox) = play_channel();
    let (client, server) = tokio::io::duplex(64 * 1024);
    let peer = runtime.spawn(peer(server)).map_err(|e| e.to_string())?;
    let session = runtime
        .block_on(Session::admit(
            client,
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: protocol::CharacterId::decode(&id(4)).map_err(|e| e.to_string())?,
                admission_material: b"highscores-battleye",
                client_build_id: "highscores-battleye-test",
                supported_capabilities: CAPS,
                deadline: Duration::from_secs(3),
            },
        ))
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;
    let runner = runtime
        .spawn(run_session(session, commands, outbox))
        .map_err(|e| e.to_string())?;
    let activation =
        (|| {
            let mut app = open_highscores(link)?;
            settle(&mut app)?;
            let world = wire::WorldId::decode(&id(2)).map_err(|e| e.to_string())?;
            click(&mut app, Kind::Menu(dropdown::Filter::Protection))?;
            click(&mut app, Kind::Protection(Some(Protection::Unprotected)))?;
            click(&mut app, Kind::Menu(dropdown::Filter::World))?;
            assert!(
                !app.world_mut()
                    .query::<&Action>()
                    .iter(app.world())
                    .any(|a| a.kind == Kind::World(Some(world)))
            );
            click(&mut app, Kind::Dismiss)?;
            click(&mut app, Kind::Menu(dropdown::Filter::Protection))?;
            click(&mut app, Kind::Protection(None))?;
            click(&mut app, Kind::Menu(dropdown::Filter::World))?;
            let button = app
                .world_mut()
                .query::<(Entity, &Action, &Children)>()
                .iter(app.world())
                .find(|(_, action, _)| action.kind == Kind::World(Some(world)))
                .ok_or("BattlEye World choice")?;
            assert!(
                button.2.iter().any(|child| app
                    .world()
                    .get::<Text>(child)
                    .is_some_and(|text| text.0
                        == "Named World (Optional PvP) · BattlEye protected since launch"))
            );
            let entity = button.0;
            app.world_mut().trigger(Activate { entity });
            app.update();
            settle(&mut app)?;
            click(&mut app, Kind::Submit)
        })();
    runtime
        .block_on(async {
            tokio::time::timeout(Duration::from_secs(5), async {
                runner.await.map_err(|e| e.to_string())?;
                peer.await
                    .map_err(|e| e.to_string())?
                    .map_err(|e| e.to_string())
            })
            .await
            .map_err(|e| e.to_string())?
        })
        .map_err(|e| e.to_string())??;
    activation
}
