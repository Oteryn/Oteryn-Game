use oteryn_client::play::{play_channel, run_session};
use oteryn_protocol_oteryn as wire;
use oteryn_session::{Admission, Session, read_frame, write_frame};
use std::time::Duration;
use tokio::io::DuplexStream;
use wire::actor_spell_catalog::{
    CAPABILITY_ACTOR_SPELL_CATALOG_V1, STATE_DOMAIN_ACTOR_SPELL_CATALOG,
};
use wire::skill_display::{
    CAPABILITY_SKILL_DISPLAY_V1, COMMAND_TYPE_SKILL_DISPLAY_QUERY, SkillDisplay,
};

type Error = Box<dyn std::error::Error + Send + Sync>;
const DEADLINE: Duration = Duration::from_secs(5);
const CAPS: &[u32] = &[
    CAPABILITY_ACTOR_SPELL_CATALOG_V1,
    CAPABILITY_SKILL_DISPLAY_V1,
];

// A Light Healing catalogue entry at level 8, with both learning and availability set.
const LEARNED_CATALOG: &[u8] =
    b"\x0a\x22\x08\x13\x12\x0dLight Healing\x1a\x05exura\x20\x08\x28\x14\x40\x01\x48\x01\x50\x01";

fn id(marker: u8) -> [u8; 16] {
    let mut bytes = [marker; 16];
    bytes[6] = 0x70;
    bytes[8] = 0x80;
    bytes
}

fn skills_wire(earned: bool) -> [u8; 224] {
    let mut bytes = [0; 224];
    for family in 0..8 {
        let level = match (family, earned) {
            (0, _) => 0_u16,
            (1, true) => 11,
            _ => 10,
        };
        let offset = family * 20;
        bytes[offset..offset + 2].copy_from_slice(&level.to_le_bytes());
        let required: u64 = match (family, earned) {
            (0, _) => 1600,
            (1, true) => 75,
            _ => 50,
        };
        bytes[offset + 10..offset + 18].copy_from_slice(&required.to_le_bytes());
        let loyalty = if family == 1 { 11_u16 } else { level };
        let offset = 175 + 2 * family;
        bytes[offset..offset + 2].copy_from_slice(&loyalty.to_le_bytes());
        let current = match (family, earned) {
            (1, false) => 12_u32,
            (1, true) => 13,
            _ => u32::from(loyalty),
        };
        let offset = 192 + 4 * family;
        bytes[offset..offset + 4].copy_from_slice(&current.to_le_bytes());
    }
    let (level, xp): (u32, u64) = if earned { (8, 4200) } else { (7, 4199) };
    if !earned {
        bytes[22..30].copy_from_slice(&49_u64.to_le_bytes());
        bytes[38..40].copy_from_slice(&9800_u16.to_le_bytes());
        bytes[172..174].copy_from_slice(&9993_u16.to_le_bytes());
    }
    bytes[160..164].copy_from_slice(&level.to_le_bytes());
    bytes[164..172].copy_from_slice(&xp.to_le_bytes());
    bytes[174] = 10;
    bytes[191] = 1;
    bytes
}

async fn accept(peer: &mut DuplexStream) -> Result<(), Error> {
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
    let position =
        wire::world_spatial::encode_world_spatial(&wire::world_spatial::WorldSpatialObservation {
            content_generation: [17; 32],
            actor_position: wire::world_spatial::ActorPosition {
                x: 100,
                y: 200,
                floor: 0,
            },
        });
    let overlay = wire::world_object::encode_world_object_overlay_snapshot(&[])
        .map_err(|error| format!("{error:?}"))?;
    for frame in wire::encode_single_chunk_snapshot(
        1,
        1,
        1,
        &[
            wire::DomainSnapshot {
                domain_id: 1,
                revision: 1,
                snapshot_type: 1,
                payload: &position,
            },
            wire::DomainSnapshot {
                domain_id: 2,
                revision: 1,
                snapshot_type: 1,
                payload: &overlay,
            },
            wire::DomainSnapshot {
                domain_id: STATE_DOMAIN_ACTOR_SPELL_CATALOG,
                revision: 1,
                snapshot_type: 1,
                payload: &[],
            },
        ],
    )? {
        write_frame(peer, &frame).await?;
    }
    Ok(())
}

#[test]
fn earned_xp_and_spell_replay_refresh_client_skills_and_keep_one_catalog_entry() -> Result<(), Error>
{
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            oteryn_client_runtime::ClientRuntime::new()?.block_on(async {
                let (client, mut peer) = tokio::io::duplex(64 << 10);
                let (server, session) = tokio::join!(
                    accept(&mut peer),
                    Session::admit(
                        client,
                        Admission {
                            appearance_items: None,
                            schema_revision: 1,
                            character_id: wire::CharacterId::decode(&id(4))?,
                            admission_material: b"c14-progression-replay",
                            client_build_id: "c14-progression-replay",
                            supported_capabilities: CAPS,
                            deadline: DEADLINE,
                        }
                    ),
                );
                server?;
                let (link, commands, outbox) = play_channel();
                let task = tokio::spawn(run_session(session?, commands, outbox));
                tokio::time::timeout(DEADLINE, async {
                    while !link.skill_progress_panel().complete_selected {
                        tokio::task::yield_now().await;
                    }
                })
                .await?;

                let mut sequence = 2;
                let mut earned_command = None;
                for (phase, earned) in [(1, false), (2, true), (3, true)] {
                    link.skill_progress_request();
                    let frame = tokio::time::timeout(DEADLINE, read_frame(&mut peer)).await??;
                    let envelope = wire::decode_wire_envelope(&frame)?;
                    let command = envelope.client_command(1)?;
                    assert_eq!(command.command_type, COMMAND_TYPE_SKILL_DISPLAY_QUERY);
                    assert!(command.payload.is_empty());
                    if earned {
                        write_frame(
                            &mut peer,
                            &wire::encode_state_delta(
                                1,
                                sequence,
                                STATE_DOMAIN_ACTOR_SPELL_CATALOG,
                                phase - 1,
                                phase,
                                1,
                                LEARNED_CATALOG,
                            )?,
                        )
                        .await?;
                        sequence += 1;
                    }
                    let payload = skills_wire(earned);
                    if let Some(previous) = earned_command {
                        write_frame(
                            &mut peer,
                            &wire::encode_command_result(
                                1,
                                sequence,
                                previous,
                                wire::CommandStatus::DuplicateReplay,
                                &payload,
                            )?,
                        )
                        .await?;
                        sequence += 1;
                    }
                    if phase == 2 {
                        earned_command = Some(command.command_id);
                    }
                    write_frame(
                        &mut peer,
                        &wire::encode_command_result(
                            1,
                            sequence,
                            command.command_id,
                            wire::CommandStatus::Accepted,
                            &payload,
                        )?,
                    )
                    .await?;
                    sequence += 1;
                    tokio::time::timeout(DEADLINE, async {
                        while link.skill_progress_panel().pending
                            || link.spell_catalog_panel().catalog.revision() != Some(phase)
                        {
                            tokio::task::yield_now().await;
                        }
                    })
                    .await
                    .map_err(|error| format!("phase {phase} panel publication: {error}"))?;
                    let skills: SkillDisplay =
                        link.skill_progress_panel().complete.ok_or("skills")?;
                    let expected = if earned {
                        (8, 4200, 11, 13)
                    } else {
                        (7, 4199, 10, 12)
                    };
                    assert_eq!(
                        (
                            skills.level,
                            skills.experience,
                            skills.trained.skills[1].level,
                            skills.current_levels.ok_or("current skills")?[1]
                        ),
                        expected
                    );
                    let panel = link.spell_catalog_panel();
                    if earned {
                        let [entry] = panel.catalog.entries() else {
                            return Err("expected one learned spell".into());
                        };
                        assert_eq!(entry.words, "exura");
                        assert!(entry.learned && entry.available);
                    } else {
                        assert!(panel.catalog.entries().is_empty());
                    }
                }
                drop(peer);
                tokio::time::timeout(DEADLINE, task).await??;
                Ok::<(), Error>(())
            })
        })?
        .join()
        .map_err(|_| "progression replay thread panicked")??
}
