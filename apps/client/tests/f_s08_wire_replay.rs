use oteryn_client::play::{play_channel, run_session};
use oteryn_client_ui::pvp_expert::Intent;
use oteryn_protocol_oteryn::{self as wire, attack, pvp_expert as expert};
use oteryn_session::{Admission, Session, SessionError, read_frame, write_frame};
use std::time::Duration;
use tokio::io::DuplexStream;
use wire::world_spatial::ActorPosition;
use wire::world_spatial_entities::{self as spatial, EntityRef};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error + Send + Sync>>;
const CAPS: &[u32] = &[6, 17, 42, 87, 134];
const GAME_GENERATION: u64 = 2;
const POSITION: ActorPosition = ActorPosition {
    x: 100,
    y: 200,
    floor: 0,
};
const CONTENT: [u8; 32] = [0xa1; 32];
const PLAYER: EntityRef = EntityRef {
    identity: [
        151, 173, 203, 168, 172, 93, 131, 75, 36, 24, 97, 103, 235, 25, 168, 209,
    ],
    generation: 1,
};
// Serialized by the live dispatch owner in f_s08_target_matrix.rs. The Optional
// world capture follows a Red Fist request with secure mode off. The three
// skull payloads use the same target placement in the Open world.
const MODE_OVERRIDE: &[u8] = &[0x08, 0x02, 0x10, 0x01, 0x18, 0x00, 0x20, 0x00];
const SKULL_PROGRESSION: [(u8, &str, &[u8]); 3] = [
    (
        3,
        "White",
        &[
            0x0a, 0x18, 0x0a, 0x10, 0x34, 0x3a, 0xde, 0x02, 0x83, 0x5b, 0x9c, 0x63, 0x1d, 0x3f,
            0xff, 0xc2, 0xf3, 0xe1, 0x25, 0xd6, 0x10, 0x01, 0x18, 0x00, 0x20, 0x00, 0x0a, 0x18,
            0x0a, 0x10, 0x97, 0xad, 0xcb, 0xa8, 0xac, 0x5d, 0x83, 0x4b, 0x24, 0x18, 0x61, 0x67,
            0xeb, 0x19, 0xa8, 0xd1, 0x10, 0x01, 0x18, 0x00, 0x20, 0x03,
        ],
    ),
    (
        4,
        "Red",
        &[
            0x0a, 0x18, 0x0a, 0x10, 0x34, 0x3a, 0xde, 0x02, 0x83, 0x5b, 0x9c, 0x63, 0x1d, 0x3f,
            0xff, 0xc2, 0xf3, 0xe1, 0x25, 0xd6, 0x10, 0x01, 0x18, 0x00, 0x20, 0x00, 0x0a, 0x18,
            0x0a, 0x10, 0x97, 0xad, 0xcb, 0xa8, 0xac, 0x5d, 0x83, 0x4b, 0x24, 0x18, 0x61, 0x67,
            0xeb, 0x19, 0xa8, 0xd1, 0x10, 0x01, 0x18, 0x00, 0x20, 0x04,
        ],
    ),
    (
        5,
        "Black",
        &[
            0x0a, 0x18, 0x0a, 0x10, 0x34, 0x3a, 0xde, 0x02, 0x83, 0x5b, 0x9c, 0x63, 0x1d, 0x3f,
            0xff, 0xc2, 0xf3, 0xe1, 0x25, 0xd6, 0x10, 0x01, 0x18, 0x00, 0x20, 0x00, 0x0a, 0x18,
            0x0a, 0x10, 0x97, 0xad, 0xcb, 0xa8, 0xac, 0x5d, 0x83, 0x4b, 0x24, 0x18, 0x61, 0x67,
            0xeb, 0x19, 0xa8, 0xd1, 0x10, 0x01, 0x18, 0x00, 0x20, 0x05,
        ],
    ),
];
const TIMEOUT: Duration = Duration::from_secs(5);

fn id(marker: u8) -> [u8; 16] {
    let mut id = [marker; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    id
}

fn debug(error: impl std::fmt::Debug) -> Box<dyn std::error::Error + Send + Sync> {
    format!("{error:?}").into()
}

async fn accept(
    peer: &mut DuplexStream,
    initial: expert::ExpertFightModes,
    target_generation: u64,
) -> TestResult {
    read_frame(peer).await?;
    write_frame(
        peer,
        &wire::encode_server_accepted(&wire::ServerAcceptedValue {
            game_session_id: wire::GameSessionId::decode(&id(1))?,
            world_id: wire::WorldId::decode(&id(2))?,
            channel_id: wire::ChannelId::decode(&id(3))?,
            connection_generation: GAME_GENERATION,
            current_server_sequence: 0,
            next_command_id: 1,
            schema_revision: 1,
            selected_capabilities: CAPS,
        })?,
    )
    .await?;
    let roster = wire::party_skull::decode_party_icons(SKULL_PROGRESSION[0].2).map_err(debug)?;
    let observer = roster
        .iter()
        .find(|icon| icon.entity != PLAYER)
        .ok_or("captured observer")?
        .entity;
    let entities = roster
        .into_iter()
        .map(|icon| spatial::WorldSpatialEntity {
            motion: None,
            display_name: None,
            kind: spatial::EntityKind::Player,
            entity: if icon.entity == PLAYER {
                EntityRef {
                    generation: target_generation,
                    ..PLAYER
                }
            } else {
                icon.entity
            },
            position: POSITION,
            detail: spatial::EntityDetail::Actor {
                direction: wire::world_spatial::StepDirection::South,
                appearance_ref: 1,
                health_percent: 100,
            },
        })
        .collect();
    let entities =
        spatial::encode_world_spatial_entities_snapshot(&spatial::WorldSpatialEntitiesSnapshot {
            content_generation: CONTENT,
            actor_position: POSITION,
            own_identity: observer.identity,
            entities,
        })
        .map_err(debug)?;
    let overlay = wire::world_object::encode_world_object_overlay_snapshot(&[]).map_err(debug)?;
    let combat = attack::encode_actor_combat_state(&attack::ActorCombatState {
        target: None,
        modes: initial.modes,
        in_fight: false,
    })
    .map_err(debug)?;
    let encoded_modes = expert::encode_expert_fight_modes(&initial);
    let domains = [
        (1, 2, &entities),
        (2, 1, &overlay),
        (10, 1, &combat),
        (52, 1, &encoded_modes),
    ]
    .map(|(domain_id, snapshot_type, payload)| wire::DomainSnapshot {
        domain_id,
        snapshot_type,
        revision: 1,
        payload,
    });
    for frame in wire::encode_single_chunk_snapshot(GAME_GENERATION, 1, 1, &domains)? {
        write_frame(peer, &frame).await?;
    }
    Ok(())
}

async fn open(
    initial: expert::ExpertFightModes,
    target_generation: u64,
) -> TestResult<(Session<DuplexStream>, DuplexStream)> {
    let (client, mut peer) = tokio::io::duplex(64 << 10);
    let (accepted, session) = tokio::join!(
        accept(&mut peer, initial, target_generation),
        Session::admit(
            client,
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: wire::CharacterId::decode(&id(4))?,
                admission_material: b"s08",
                client_build_id: "s08-wire-replay",
                supported_capabilities: CAPS,
                deadline: TIMEOUT,
            }
        ),
    );
    accepted?;
    Ok((session?, peer))
}

fn skull_frame(sequence: u64, revision: u64, payload: &[u8]) -> TestResult<Vec<u8>> {
    let mut body =
        spatial::encode_world_spatial_entities_delta(&spatial::WorldSpatialEntitiesDelta {
            content_generation: CONTENT,
            actor_position: POSITION,
            enter: vec![],
            update: vec![],
            leave: vec![],
        })
        .map_err(debug)?;
    let length = u8::try_from(payload.len())?;
    assert!(
        length < 128,
        "fixture sidecar length must use one varint byte"
    );
    body.extend([0x32, length]); // Spatial delta field 6, length-delimited PartyIcons.
    body.extend_from_slice(payload);
    Ok(wire::encode_state_delta(
        GAME_GENERATION,
        sequence,
        1,
        revision,
        revision + 1,
        2,
        &body,
    )?)
}

async fn condition(mut ready: impl FnMut() -> bool) -> TestResult {
    tokio::time::timeout(TIMEOUT, async {
        while !ready() {
            tokio::task::yield_now().await;
        }
    })
    .await?;
    Ok(())
}

#[test]
fn f_s08_client_confirms_overridden_mode_and_skull_progression() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async {
                    let initial = expert::ExpertFightModes {
                        expert: expert::ExpertMode::WhiteHand,
                        ..expert::ExpertFightModes::default()
                    };
                    let (session, mut peer) = open(initial, PLAYER.generation).await?;
                    let (link, commands, outbox) = play_channel();
                    let play = tokio::spawn(run_session(session, commands, outbox));
                    condition(|| link.pvp_expert_panel().confirmed == Some(initial)).await?;
                    let requested = expert::ExpertFightModes {
                        modes: attack::FightModes {
                            secure: false,
                            ..initial.modes
                        },
                        expert: expert::ExpertMode::RedFist,
                    };
                    link.pvp_expert_edit(2, "0".into());
                    link.pvp_expert_edit(3, "3".into());
                    link.pvp_expert_request(Intent::Apply);
                    let command = tokio::time::timeout(TIMEOUT, read_frame(&mut peer)).await??;
                    let command =
                        wire::decode_wire_envelope(&command)?.client_command(GAME_GENERATION)?;
                    assert_eq!(
                        command.command_type,
                        expert::COMMAND_TYPE_EXPERT_FIGHT_MODES_INTENT
                    );
                    assert_eq!(
                        expert::decode_expert_fight_modes(command.payload).map_err(debug)?,
                        requested
                    );
                    write_frame(
                        &mut peer,
                        &wire::encode_command_result(
                            GAME_GENERATION,
                            2,
                            command.command_id,
                            wire::CommandStatus::Accepted,
                            &attack::encode_attack_intent_result(
                                attack::AttackIntentDisposition::Ok,
                            ),
                        )?,
                    )
                    .await?;
                    condition(|| !link.pvp_expert_panel().pending).await?;
                    assert_eq!(link.pvp_expert_panel().confirmed, Some(initial));
                    let confirmed = expert::ExpertFightModes {
                        expert: expert::ExpertMode::Dove,
                        ..requested
                    };
                    write_frame(
                        &mut peer,
                        &wire::encode_state_delta(GAME_GENERATION, 3, 52, 1, 2, 1, MODE_OVERRIDE)?,
                    )
                    .await?;
                    for (offset, (skull, label, payload)) in
                        SKULL_PROGRESSION.into_iter().enumerate()
                    {
                        let offset = u64::try_from(offset)?;
                        write_frame(&mut peer, &skull_frame(4 + offset, 1 + offset, payload)?)
                            .await?;
                        condition(|| {
                            link.party_skull_panel()
                                .icons
                                .iter()
                                .any(|icon| icon.entity == PLAYER && icon.skull == skull)
                        })
                        .await?;
                        let panel = link.party_skull_panel();
                        assert_eq!(
                            panel.icons,
                            wire::party_skull::decode_party_icons(payload).map_err(debug)?
                        );
                        let player = panel
                            .icons
                            .iter()
                            .find(|icon| icon.entity == PLAYER)
                            .ok_or("visible skull target")?;
                        assert_eq!((player.shield, player.skull), (0, skull));
                        assert!(panel.summary.contains(&format!("Skull: {label}")));
                    }
                    assert_eq!(link.pvp_expert_panel().confirmed, Some(confirmed));
                    drop(peer);
                    tokio::time::timeout(TIMEOUT, play).await??;

                    let (mut session, mut peer) = open(confirmed, PLAYER.generation).await?;
                    write_frame(
                        &mut peer,
                        &wire::encode_state_delta(
                            GAME_GENERATION - 1,
                            2,
                            expert::STATE_DOMAIN_EXPERT_FIGHT_MODES,
                            1,
                            2,
                            1,
                            &expert::encode_expert_fight_modes(&initial),
                        )?,
                    )
                    .await?;
                    assert!(matches!(
                        session.wait_for_events(TIMEOUT).await,
                        Err(SessionError::ConnectionGenerationMismatch {
                            expected: 2,
                            actual: 1
                        })
                    ));
                    assert!(session.take_events().is_empty());

                    let (mut session, mut peer) = open(confirmed, PLAYER.generation + 1).await?;
                    write_frame(&mut peer, &skull_frame(2, 1, SKULL_PROGRESSION[1].2)?).await?;
                    let error = session.wait_for_events(TIMEOUT).await;
                    assert!(matches!(
                        error,
                        Err(SessionError::Protocol(
                            wire::FoundationProtocolError::MalformedFrame
                        ))
                    ));
                    assert!(session.take_events().is_empty());
                    Ok(())
                })
        })?
        .join()
        .map_err(|_| "S08 client replay thread panicked")?
}
