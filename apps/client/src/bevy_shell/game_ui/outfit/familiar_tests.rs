use super::*;
use oteryn_protocol_oteryn::{
    self as wire, appearance::familiar, world_spatial_entities as spatial,
};
use oteryn_session::{Admission, Session, read_frame, write_frame};
use std::time::Duration;
use tokio::io::{AsyncReadExt, DuplexStream};

type Error = Box<dyn std::error::Error + Send + Sync>;
type Exchange = (u32, &'static [u8], wire::CommandStatus, Vec<u8>);
const WAIT: Duration = Duration::from_secs(5);
const FIRST: &str = "oteryn:creature.knight-familiar";
const SECOND: &str = "oteryn:creature.knight-familiar-2";

fn id(value: u8) -> [u8; 16] {
    let mut bytes = [value; 16];
    bytes[6] = 0x70;
    bytes[8] = 0x80;
    bytes
}

async fn peer(
    mut stream: DuplexStream,
    caps: &[u32],
    exchanges: Vec<Exchange>,
) -> Result<(), Error> {
    let bootstrap = read_frame(&mut stream).await?;
    assert_eq!(
        wire::decode_wire_envelope(&bootstrap)?
            .client_bootstrap()?
            .supported_capabilities,
        caps
    );
    let accepted = wire::encode_server_accepted(&wire::ServerAcceptedValue {
        game_session_id: wire::GameSessionId::decode(&id(2))?,
        world_id: wire::WorldId::decode(&id(3))?,
        channel_id: wire::ChannelId::decode(&id(4))?,
        connection_generation: 1,
        current_server_sequence: 0,
        next_command_id: 1,
        schema_revision: 1,
        selected_capabilities: caps,
    })?;
    write_frame(&mut stream, &accepted).await?;

    let mut appearance = wire::appearance::Snapshot::decode(include_bytes!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../crates/protocol-oteryn/tests/fixtures/appearance_snapshot_v1.bin"
    )))
    .map_err(|error| format!("{error:?}"))?;
    let binding = appearance.bindings.first_mut().ok_or("own appearance")?;
    binding.entity.identity = id(1);
    let position = wire::world_spatial::ActorPosition {
        x: 100,
        y: 200,
        floor: 7,
    };
    let entities =
        spatial::encode_world_spatial_entities_snapshot(&spatial::WorldSpatialEntitiesSnapshot {
            content_generation: appearance.catalogue.context.content_generation,
            actor_position: position,
            own_identity: id(1),
            entities: vec![spatial::WorldSpatialEntity {
                motion: None,
                display_name: None,
                kind: spatial::EntityKind::Player,
                entity: binding.entity,
                position,
                detail: spatial::EntityDetail::Actor {
                    direction: wire::world_spatial::StepDirection::South,
                    appearance_ref: binding.appearance_ref,
                    health_percent: 100,
                },
            }],
        })
        .map_err(|error| format!("{error:?}"))?;
    let overlay = wire::world_object::encode_world_object_overlay_snapshot(&[])
        .map_err(|error| format!("{error:?}"))?;
    let appearance = appearance.encode().map_err(|error| format!("{error:?}"))?;
    let domains = [(1, 2, entities), (2, 1, overlay), (21, 1, appearance)];
    let domains = domains
        .each_ref()
        .map(|(domain, kind, payload)| wire::DomainSnapshot {
            domain_id: *domain,
            revision: 1,
            snapshot_type: *kind,
            payload,
        });
    for frame in wire::encode_single_chunk_snapshot(1, 1, 1, &domains)? {
        write_frame(&mut stream, &frame).await?;
    }

    for (id, (kind, payload, status, result)) in (1..).zip(exchanges) {
        assert_eq!(
            read_frame(&mut stream).await?,
            wire::encode_client_command(
                1,
                &wire::ClientCommandValue {
                    command_id: id,
                    command_type: kind,
                    payload,
                }
            )?,
        );
        write_frame(
            &mut stream,
            &wire::encode_command_result(1, id + 1, id, status, &result)?,
        )
        .await?;
    }
    assert_eq!(stream.read(&mut [0]).await?, 0, "unexpected commands");
    Ok(())
}

fn has_caption(app: &mut App, expected: &str) -> bool {
    app.world_mut()
        .query::<&Text>()
        .iter(app.world())
        .any(|text| text.0 == expected)
}

fn project_until(app: &mut App, expected: &str) -> Result<(), Error> {
    let deadline = std::time::Instant::now() + WAIT;
    loop {
        app.update();
        if has_caption(app, expected) {
            return Ok(());
        }
        if std::time::Instant::now() >= deadline {
            return Err(format!("outfit window never displayed {expected:?}").into());
        }
        std::thread::yield_now();
    }
}

fn click(app: &mut App, label: &str) -> Result<(), Error> {
    let entity = app
        .world_mut()
        .query::<(&Text, &ChildOf)>()
        .iter(app.world())
        .find_map(|(text, parent)| (text.0 == label).then_some(parent.parent()))
        .ok_or_else(|| format!("missing outfit action {label:?}"))?;
    app.world_mut().trigger(Activate { entity });
    Ok(())
}

fn view(root_revision: u64, selected: &str) -> Result<Vec<u8>, Error> {
    let choices = [(FIRST, 128), (SECOND, 130)].map(|(key, look_type)| familiar::Choice {
        key: key.into(),
        look_type,
    });
    let selected = choices
        .iter()
        .find(|choice| choice.key == selected)
        .ok_or("fixture choice")?;
    familiar::View {
        root_revision,
        selected: Some(familiar::Choice {
            key: selected.key.clone(),
            look_type: selected.look_type,
        }),
        choices: Vec::from(choices),
    }
    .encode()
    .ok_or_else(|| "valid familiar catalogue".into())
}

async fn scenario(caps: &'static [u32], exchanges: Vec<Exchange>) -> Result<(), Error> {
    let (client, server) = tokio::io::duplex(64 * 1024);
    let server = tokio::spawn(peer(server, caps, exchanges));
    let session = Session::admit(
        client,
        Admission {
            appearance_items: None,
            schema_revision: 1,
            character_id: wire::CharacterId::decode(&id(1))?,
            admission_material: b"familiar-appearance",
            client_build_id: "familiar-outfit-test",
            supported_capabilities: caps,
            deadline: WAIT,
        },
    )
    .await?;
    let (link, commands, outbox) = crate::play::play_channel();
    let task = tokio::spawn(crate::play::run_session(session, commands, outbox));
    tokio::time::timeout(WAIT, async {
        while link.appearance_panel().catalogue.is_none() {
            tokio::task::yield_now().await;
        }
    })
    .await?;
    link.appearance_open();
    let mut app = outfit_app(link).map_err(|error| error.to_string())?;
    if caps.contains(&familiar::CAPABILITY_FAMILIAR_APPEARANCE_V1) {
        // Opening the native editor queries the familiar catalogue.
        project_until(&mut app, &format!("Current familiar: {FIRST}"))?;
        click(&mut app, SECOND)?;
        project_until(&mut app, "Apply familiar")?;
        click(&mut app, "Apply familiar")?;
        project_until(&mut app, "The server confirmed the request")?;
        project_until(&mut app, &format!("Current familiar: {SECOND}"))?;
        click(&mut app, FIRST)?;
        project_until(&mut app, "Apply familiar")?;
        click(&mut app, "Apply familiar")?;
        project_until(&mut app, "The server refused the appearance request")?;
        assert!(has_caption(
            &mut app,
            &format!("Current familiar: {SECOND}")
        ));
    } else {
        assert!(has_caption(&mut app, "Outfit"));
        assert!(!has_caption(&mut app, "Refresh familiars"));
    }
    drop(app);
    tokio::time::timeout(WAIT, task).await??;
    tokio::time::timeout(WAIT, server).await???;
    Ok(())
}

#[test]
fn outfit_gap_0579_familiar_appearance() -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            oteryn_client_runtime::ClientRuntime::new()?.block_on(async {
                scenario(&[6, 25], vec![]).await?;
                scenario(
                    &[6, 25, familiar::CAPABILITY_FAMILIAR_APPEARANCE_V1],
                    vec![
                        (
                            familiar::QUERY,
                            b"",
                            wire::CommandStatus::Accepted,
                            view(7, FIRST)?,
                        ),
                        (
                            familiar::CHANGE,
                            br#"{"root_revision":7,"key":"oteryn:creature.knight-familiar-2"}"#,
                            wire::CommandStatus::Accepted,
                            view(8, SECOND)?,
                        ),
                        (
                            familiar::CHANGE,
                            br#"{"root_revision":8,"key":"oteryn:creature.knight-familiar"}"#,
                            wire::CommandStatus::Rejected,
                            vec![],
                        ),
                    ],
                )
                .await
            })?
        })?
        .join()
        .map_err(|_| "familiar appearance test thread")?
}
