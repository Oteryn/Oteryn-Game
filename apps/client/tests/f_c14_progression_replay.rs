use oteryn_client::combat_input::CombatCommand;
use oteryn_client::play::{play_channel, run_session};
use oteryn_protocol_oteryn as wire;
use oteryn_session::{Admission, Session, read_frame, write_frame};
use std::num::NonZeroU32;
use std::time::Duration;
use tokio::io::DuplexStream;
use wire::actor_spell;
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

// The skill replies and the Light Healing catalog entry were captured from
// native_lethal_hit_trains_fist_crosses_an_xp_threshold_and_refreshes_spell_knowledge.
// Session envelopes and command IDs are rebuilt for this replay, with the recorded payloads.
const SKILLS_BEFORE: &[u8] = b"\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x40\x06\x00\x00\x00\x00\
    \x00\x00\x00\x00\x0a\x00\x31\x00\x00\x00\x00\x00\x00\x00\x32\x00\
    \x00\x00\x00\x00\x00\x00\x48\x26\x0a\x00\x00\x00\x00\x00\x00\x00\
    \x00\x00\x32\x00\x00\x00\x00\x00\x00\x00\x00\x00\x0a\x00\x00\x00\
    \x00\x00\x00\x00\x00\x00\x32\x00\x00\x00\x00\x00\x00\x00\x00\x00\
    \x0a\x00\x00\x00\x00\x00\x00\x00\x00\x00\x32\x00\x00\x00\x00\x00\
    \x00\x00\x00\x00\x0a\x00\x00\x00\x00\x00\x00\x00\x00\x00\x1e\x00\
    \x00\x00\x00\x00\x00\x00\x00\x00\x0a\x00\x00\x00\x00\x00\x00\x00\
    \x00\x00\x64\x00\x00\x00\x00\x00\x00\x00\x00\x00\x0a\x00\x00\x00\
    \x00\x00\x00\x00\x00\x00\x14\x00\x00\x00\x00\x00\x00\x00\x00\x00\
    \x07\x00\x00\x00\x67\x10\x00\x00\x00\x00\x00\x00\x0a\x27\x00\x00\
    \x00\x0a\x00\x0a\x00\x0a\x00\x0a\x00\x0a\x00\x0a\x00\x0a\x00\x01\
    \x00\x00\x00\x00\x0a\x00\x00\x00\x0a\x00\x00\x00\x0a\x00\x00\x00\
    \x0a\x00\x00\x00\x0a\x00\x00\x00\x0a\x00\x00\x00\x0a\x00\x00\x00";
const SKILLS_AFTER: &[u8] = b"\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x40\x06\x00\x00\x00\x00\
    \x00\x00\x00\x00\x0b\x00\x00\x00\x00\x00\x00\x00\x00\x00\x4b\x00\
    \x00\x00\x00\x00\x00\x00\x00\x00\x0a\x00\x00\x00\x00\x00\x00\x00\
    \x00\x00\x32\x00\x00\x00\x00\x00\x00\x00\x00\x00\x0a\x00\x00\x00\
    \x00\x00\x00\x00\x00\x00\x32\x00\x00\x00\x00\x00\x00\x00\x00\x00\
    \x0a\x00\x00\x00\x00\x00\x00\x00\x00\x00\x32\x00\x00\x00\x00\x00\
    \x00\x00\x00\x00\x0a\x00\x00\x00\x00\x00\x00\x00\x00\x00\x1e\x00\
    \x00\x00\x00\x00\x00\x00\x00\x00\x0a\x00\x00\x00\x00\x00\x00\x00\
    \x00\x00\x64\x00\x00\x00\x00\x00\x00\x00\x00\x00\x0a\x00\x00\x00\
    \x00\x00\x00\x00\x00\x00\x14\x00\x00\x00\x00\x00\x00\x00\x00\x00\
    \x08\x00\x00\x00\x70\x10\x00\x00\x00\x00\x00\x00\x24\x00\x00\x00\
    \x00\x0b\x00\x0a\x00\x0a\x00\x0a\x00\x0a\x00\x0a\x00\x0a\x00\x01\
    \x00\x00\x00\x00\x0b\x00\x00\x00\x0a\x00\x00\x00\x0a\x00\x00\x00\
    \x0a\x00\x00\x00\x0a\x00\x00\x00\x0a\x00\x00\x00\x0a\x00\x00\x00";
const CATALOG_BEFORE: &[u8] = b"\x0a\x27\x08\x84\x01\x12\x0d\x4c\x69\x67\x68\x74\x20\x48\x65\x61\
    \x6c\x69\x6e\x67\x1a\x05\x65\x78\x75\x72\x61\x20\x08\x28\x14\x30\
    \x00\x38\x00\x40\x00\x48\x00\x50\x02";
const CATALOG_AFTER: &[u8] = b"\x0a\x27\x08\x84\x01\x12\x0d\x4c\x69\x67\x68\x74\x20\x48\x65\x61\
    \x6c\x69\x6e\x67\x1a\x05\x65\x78\x75\x72\x61\x20\x08\x28\x14\x30\
    \x00\x38\x00\x40\x01\x48\x01\x50\x02";

fn id(marker: u8) -> [u8; 16] {
    let mut bytes = [marker; 16];
    bytes[6] = 0x70;
    bytes[8] = 0x80;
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
                payload: CATALOG_BEFORE,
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
                                CATALOG_AFTER,
                            )?,
                        )
                        .await?;
                        sequence += 1;
                    }
                    let payload = if earned { SKILLS_AFTER } else { SKILLS_BEFORE };
                    if let Some(previous) = earned_command {
                        write_frame(
                            &mut peer,
                            &wire::encode_command_result(
                                1,
                                sequence,
                                previous,
                                wire::CommandStatus::DuplicateReplay,
                                payload,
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
                            payload,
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
                        (8, 4208, 11, 11)
                    } else {
                        (7, 4199, 10, 10)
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
                    let [entry] = panel.catalog.entries() else {
                        return Err("expected exactly one Light Healing entry".into());
                    };
                    assert_eq!(entry.name, "Light Healing");
                    assert_eq!(entry.words, "exura");
                    assert_eq!((entry.learned, entry.available), (earned, earned));
                    if phase == 3 {
                        let spell = NonZeroU32::new(entry.cast_index).ok_or("cast index")?;
                        link.request_combat(CombatCommand::Cast(spell));
                        let frame = tokio::time::timeout(DEADLINE, read_frame(&mut peer)).await??;
                        let envelope = wire::decode_wire_envelope(&frame)?;
                        let command = envelope.client_command(1)?;
                        assert_eq!(
                            command.command_type,
                            actor_spell::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT
                        );
                        let intent = actor_spell::decode_spell_cast_intent(command.payload)
                            .map_err(|error| format!("{error:?}"))?;
                        assert_eq!(intent.spell, spell);
                        assert_eq!(intent.target, actor_spell::SpellTarget::None);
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
