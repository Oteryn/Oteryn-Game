use oteryn_client::play::{play_channel, run_session};
use oteryn_client_ui::charm_progression::Intent;
use oteryn_protocol_oteryn::{self as protocol, charm_progression as wire};
use oteryn_session::{Admission, Recovery, Session, read_frame, write_frame};
use std::{num::NonZeroU32, time::Duration};
use tokio::io::DuplexStream;

type TestError = Box<dyn std::error::Error + Send + Sync>;

const DEADLINE: Duration = Duration::from_secs(10);
const CAPS: &[u32] = &[1, wire::CAPABILITY_BESTIARY_CHARM_PROGRESSION_V1];

// Command 84 reply payloads recorded from the PostgreSQL fee case
// p01_expanded_charm_fees_make_exact_change_and_refund_points_only_on_reset.
const PAID_RESET: &[u8] = b"\
    \x08\x05\x10\x01\x18\xf8\xc9\x04\x22\x30\x0a\x0e\x08\x2f\x10\x88\x27\x18\xc8\x01\
    \x20\xd0\x0f\x28\x88\x27\x0a\x0e\x08\x3d\x10\x88\x27\x18\xc8\x01\x20\xd0\x0f\x28\
    \x88\x27\x0a\x0e\x08\x3f\x10\x88\x27\x18\xc8\x01\x20\xd0\x0f\x28\x88\x27\x2a\x8b\
    \x02\x0a\x08\x08\x01\x10\x02\x28\x64\x30\x01\x0a\x08\x08\x02\x10\x02\x28\x64\x30\
    \x01\x0a\x09\x08\x03\x10\x01\x28\xd8\x04\x30\x01\x0a\x08\x08\x04\x10\x02\x28\x64\
    \x30\x01\x0a\x08\x08\x05\x10\x02\x28\x64\x30\x01\x0a\x09\x08\x06\x10\x01\x28\xe8\
    \x02\x30\x01\x0a\x09\x08\x07\x10\x01\x28\xd8\x04\x30\x01\x0a\x09\x08\x08\x10\x01\
    \x28\xf0\x01\x30\x01\x0a\x09\x08\x09\x10\x01\x28\x90\x03\x30\x01\x0a\x08\x08\x0a\
    \x10\x02\x28\x64\x30\x01\x0a\x09\x08\x0b\x10\x01\x28\xc0\x02\x30\x01\x0a\x08\x08\
    \x0c\x10\x02\x28\x64\x30\x01\x0a\x09\x08\x0d\x10\x01\x28\xa0\x06\x30\x01\x0a\x08\
    \x08\x0e\x10\x02\x28\x64\x30\x01\x0a\x09\x08\x0f\x10\x01\x28\xd8\x04\x30\x01\x0a\
    \x09\x08\x10\x10\x01\x28\xd8\x04\x30\x01\x0a\x09\x08\x11\x10\x01\x28\x90\x03\x30\
    \x01\x0a\x09\x08\x12\x10\x01\x28\xf0\x01\x30\x01\x0a\x09\x08\x13\x10\x01\x28\xa0\
    \x06\x30\x01\x0a\x08\x08\x14\x10\x02\x28\x64\x30\x01\x0a\x08\x08\x15\x10\x02\x28\
    \x64\x30\x01\x0a\x08\x08\x16\x10\x02\x28\x64\x30\x01\x0a\x08\x08\x17\x10\x02\x28\
    \x64\x30\x01\x0a\x09\x08\x18\x10\x01\x28\xf0\x01\x30\x01\x0a\x09\x08\x19\x10\x01\
    \x28\xc0\x02\x30\x01\x10\xac\x02";
const NEXT_UNLOCK: &[u8] = b"\
    \x08\x02\x10\x01\x22\x30\x0a\x0e\x08\x2f\x10\x88\x27\x18\xc8\x01\x20\xd0\x0f\x28\
    \x88\x27\x0a\x0e\x08\x3d\x10\x88\x27\x18\xc8\x01\x20\xd0\x0f\x28\x88\x27\x0a\x0e\
    \x08\x3f\x10\x88\x27\x18\xc8\x01\x20\xd0\x0f\x28\x88\x27\x2a\x8e\x02\x0a\x08\x08\
    \x01\x10\x02\x28\x64\x30\x01\x0a\x08\x08\x02\x10\x02\x28\x64\x30\x01\x0a\x09\x08\
    \x03\x10\x01\x28\xd8\x04\x30\x01\x0a\x08\x08\x04\x10\x02\x28\x64\x30\x01\x0a\x08\
    \x08\x05\x10\x02\x28\x64\x30\x01\x0a\x09\x08\x06\x10\x01\x28\xe8\x02\x30\x01\x0a\
    \x09\x08\x07\x10\x01\x28\xd8\x04\x30\x01\x0a\x0b\x08\x08\x10\x01\x18\x01\x28\xe8\
    \x02\x30\x01\x0a\x09\x08\x09\x10\x01\x28\x90\x03\x30\x01\x0a\x08\x08\x0a\x10\x02\
    \x28\x64\x30\x01\x0a\x09\x08\x0b\x10\x01\x28\xc0\x02\x30\x01\x0a\x08\x08\x0c\x10\
    \x02\x28\x64\x30\x01\x0a\x09\x08\x0d\x10\x01\x28\xa0\x06\x30\x01\x0a\x08\x08\x0e\
    \x10\x02\x28\x64\x30\x01\x0a\x09\x08\x0f\x10\x01\x28\xd8\x04\x30\x01\x0a\x09\x08\
    \x10\x10\x01\x28\xd8\x04\x30\x01\x0a\x09\x08\x11\x10\x01\x28\x90\x03\x30\x01\x0a\
    \x09\x08\x12\x10\x01\x28\xf0\x01\x30\x01\x0a\x09\x08\x13\x10\x01\x28\xa0\x06\x30\
    \x01\x0a\x08\x08\x14\x10\x02\x28\x64\x30\x01\x0a\x08\x08\x15\x10\x02\x28\x64\x30\
    \x01\x0a\x08\x08\x16\x10\x02\x28\x64\x30\x01\x0a\x08\x08\x17\x10\x02\x28\x64\x30\
    \x01\x0a\x09\x08\x18\x10\x01\x28\xf0\x01\x30\x01\x0a\x09\x08\x19\x10\x01\x28\xc0\
    \x02\x30\x01\x10\x3c\x18\x32";
const RECONNECT_QUERY: &[u8] = b"\
    \x08\x01\x10\x01\x22\x30\x0a\x0e\x08\x2f\x10\x88\x27\x18\xc8\x01\x20\xd0\x0f\x28\
    \x88\x27\x0a\x0e\x08\x3d\x10\x88\x27\x18\xc8\x01\x20\xd0\x0f\x28\x88\x27\x0a\x0e\
    \x08\x3f\x10\x88\x27\x18\xc8\x01\x20\xd0\x0f\x28\x88\x27\x2a\x8e\x02\x0a\x08\x08\
    \x01\x10\x02\x28\x64\x30\x01\x0a\x08\x08\x02\x10\x02\x28\x64\x30\x01\x0a\x09\x08\
    \x03\x10\x01\x28\xd8\x04\x30\x01\x0a\x08\x08\x04\x10\x02\x28\x64\x30\x01\x0a\x08\
    \x08\x05\x10\x02\x28\x64\x30\x01\x0a\x09\x08\x06\x10\x01\x28\xe8\x02\x30\x01\x0a\
    \x09\x08\x07\x10\x01\x28\xd8\x04\x30\x01\x0a\x0b\x08\x08\x10\x01\x18\x01\x28\xe8\
    \x02\x30\x01\x0a\x09\x08\x09\x10\x01\x28\x90\x03\x30\x01\x0a\x08\x08\x0a\x10\x02\
    \x28\x64\x30\x01\x0a\x09\x08\x0b\x10\x01\x28\xc0\x02\x30\x01\x0a\x08\x08\x0c\x10\
    \x02\x28\x64\x30\x01\x0a\x09\x08\x0d\x10\x01\x28\xa0\x06\x30\x01\x0a\x08\x08\x0e\
    \x10\x02\x28\x64\x30\x01\x0a\x09\x08\x0f\x10\x01\x28\xd8\x04\x30\x01\x0a\x09\x08\
    \x10\x10\x01\x28\xd8\x04\x30\x01\x0a\x09\x08\x11\x10\x01\x28\x90\x03\x30\x01\x0a\
    \x09\x08\x12\x10\x01\x28\xf0\x01\x30\x01\x0a\x09\x08\x13\x10\x01\x28\xa0\x06\x30\
    \x01\x0a\x08\x08\x14\x10\x02\x28\x64\x30\x01\x0a\x08\x08\x15\x10\x02\x28\x64\x30\
    \x01\x0a\x08\x08\x16\x10\x02\x28\x64\x30\x01\x0a\x08\x08\x17\x10\x02\x28\x64\x30\
    \x01\x0a\x09\x08\x18\x10\x01\x28\xf0\x01\x30\x01\x0a\x09\x08\x19\x10\x01\x28\xc0\
    \x02\x30\x01\x10\x3c\x18\x32";

fn id(tag: u8) -> [u8; 16] {
    let mut bytes = [tag; 16];
    bytes[6] = 0x70;
    bytes[8] = 0x80;
    bytes
}

async fn snapshot(
    peer: &mut DuplexStream,
    generation: u64,
    sequence: u64,
) -> Result<(), TestError> {
    use protocol::world_spatial::{ActorPosition, WorldSpatialObservation, encode_world_spatial};

    let spatial = encode_world_spatial(&WorldSpatialObservation {
        content_generation: [0x11; 32],
        actor_position: ActorPosition {
            x: 100,
            y: 200,
            floor: 0,
        },
    });
    let overlay = protocol::world_object::encode_world_object_overlay_snapshot(&[])
        .map_err(|error| format!("{error:?}"))?;
    for frame in protocol::encode_single_chunk_snapshot(
        generation,
        generation,
        sequence,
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
        write_frame(peer, &frame).await?;
    }
    Ok(())
}

async fn replay(
    peer: &mut DuplexStream,
    generation: u64,
    command_id: u64,
    expected: wire::CharmProgressionAction,
    payload: &[u8],
) -> Result<(), TestError> {
    let frame = read_frame(peer).await?;
    let envelope = protocol::decode_wire_envelope(&frame)?;
    let command = envelope.client_command(generation)?;
    assert_eq!(command.command_type, wire::COMMAND_TYPE_CHARM_PROGRESSION);
    assert_eq!(command.command_id, command_id);
    assert_eq!(
        wire::decode_charm_progression_request(command.payload)
            .map_err(|error| format!("{error:?}"))?,
        expected,
    );
    write_frame(
        peer,
        &protocol::encode_command_result(
            generation,
            command_id + 1,
            command_id,
            protocol::CommandStatus::Accepted,
            payload,
        )?,
    )
    .await?;
    Ok(())
}

async fn scenario(reset: &[u8], unlocked: &[u8], restored: &[u8]) -> Result<(), TestError> {
    use wire::{CharmProgressionAction as Action, CharmProgressionOutcome as Outcome};

    let (client, mut peer) = tokio::io::duplex(1 << 20);
    let session_id = protocol::GameSessionId::decode(&id(1))?;
    let dodge = NonZeroU32::new(8).ok_or("Dodge wire ID")?;
    let unlock = Action::Unlock {
        charm: dodge,
        expected_stage: 0,
    };
    let server = async {
        let bootstrap = read_frame(&mut peer).await?;
        assert_eq!(
            protocol::decode_wire_envelope(&bootstrap)?.message_type(),
            protocol::MessageType::ClientBootstrap
        );
        write_frame(
            &mut peer,
            &protocol::encode_server_accepted(&protocol::ServerAcceptedValue {
                game_session_id: session_id,
                world_id: protocol::WorldId::decode(&id(2))?,
                channel_id: protocol::ChannelId::decode(&id(3))?,
                connection_generation: 1,
                current_server_sequence: 0,
                next_command_id: 1,
                schema_revision: 1,
                selected_capabilities: CAPS,
            })?,
        )
        .await?;
        snapshot(&mut peer, 1, 1).await?;
        replay(&mut peer, 1, 1, Action::ResetAll, reset).await?;
        replay(&mut peer, 1, 2, unlock, unlocked).await
    };
    let driving = async {
        let mut session = Session::admit(
            client,
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: protocol::CharacterId::decode(&id(4))?,
                admission_material: b"p01-recording",
                client_build_id: "p01-recorded-reset",
                supported_capabilities: CAPS,
                deadline: DEADLINE,
            },
        )
        .await?;
        for (action, expected, balance) in [
            (
                Action::ResetAll,
                Outcome::ResetAll(wire::CharmRemoveDisposition::Removed),
                300,
            ),
            (
                unlock,
                Outcome::Unlock(protocol::charm::CharmUnlockDisposition::Unlocked),
                60,
            ),
        ] {
            let request = wire::encode_charm_progression_request(&action)
                .map_err(|error| format!("{error:?}"))?;
            let reply = session
                .gated_command(
                    wire::CAPABILITY_BESTIARY_CHARM_PROGRESSION_V1,
                    wire::COMMAND_TYPE_CHARM_PROGRESSION,
                    &request,
                )
                .await?;
            let decoded = wire::decode_charm_progression_reply(&reply.payload)
                .map_err(|error| format!("{error:?}"))?;
            assert_eq!(decoded.outcome, expected);
            assert_eq!(decoded.charms.charm_points_available, balance);
            assert!(
                decoded
                    .charms
                    .charms
                    .iter()
                    .all(|charm| charm.assigned_race.is_none())
            );
            if action == Action::ResetAll {
                assert_eq!(decoded.fee_gold, 75_000);
            }
        }
        Ok::<_, TestError>(session.disconnect())
    };
    let (server_result, previous) = tokio::join!(server, driving);
    server_result?;
    let previous = previous?;

    let (client, mut peer) = tokio::io::duplex(1 << 20);
    let (link, commands, outbox) = play_channel();
    let server = async {
        let frame = read_frame(&mut peer).await?;
        let envelope = protocol::decode_wire_envelope(&frame)?;
        let resume = envelope.client_resume()?;
        assert_eq!(resume.game_session_id, session_id);
        assert_eq!(resume.last_applied_server_sequence, 3);
        write_frame(
            &mut peer,
            &protocol::encode_server_resume_accepted(&protocol::ServerResumeAcceptedValue {
                game_session_id: session_id,
                connection_generation: 2,
                current_server_sequence: 3,
                next_command_id: 3,
                schema_revision: 1,
                selected_capabilities: CAPS,
            })?,
        )
        .await?;
        snapshot(&mut peer, 2, 3).await?;
        replay(&mut peer, 2, 3, Action::Query, restored).await
    };
    let driving = async {
        let resumed = Session::resume(
            client,
            previous,
            Recovery {
                reconnect_material: b"p01-reconnect",
                schema_revision: 1,
                client_build_id: "p01-recorded-reset",
                deadline: DEADLINE,
                appearance_items: None,
            },
        )
        .await?;
        let task = tokio::spawn(run_session(resumed, commands, outbox));
        while !link.charm_progression_panel().selected {
            tokio::task::yield_now().await;
        }
        link.charm_progression_request(Intent::Query);
        let panel = loop {
            let panel = link.charm_progression_panel();
            if !panel.pending {
                break panel;
            }
            tokio::task::yield_now().await;
        };
        assert_eq!(panel.feedback, "Bestiary progress refreshed.");
        assert!(panel.summary.starts_with("Charm points: 60; "));
        let restored = panel.reply.ok_or("restored charm snapshot")?;
        assert_eq!(restored.outcome, Outcome::Query);
        assert_eq!(restored.charms.charm_points_available, 60);
        assert!(
            restored
                .charms
                .charms
                .iter()
                .all(|charm| charm.assigned_race.is_none())
        );
        let dodge = restored
            .charms
            .charms
            .iter()
            .find(|charm| charm.charm == dodge)
            .ok_or("Dodge in the replacement session snapshot")?;
        assert_eq!((dodge.unlocked_stage, dodge.next_stage_cost), (1, 360));
        drop(link);
        task.await?;
        Ok::<_, TestError>(())
    };
    let (server_result, client_result) = tokio::join!(server, driving);
    server_result?;
    client_result
}

#[test]
fn p01_client_restores_points_and_assignments_after_recorded_paid_reset_and_unlock()
-> Result<(), TestError> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?;
            runtime.block_on(async {
                tokio::time::timeout(DEADLINE, scenario(PAID_RESET, NEXT_UNLOCK, RECONNECT_QUERY))
                    .await?
            })
        })?
        .join()
        .map_err(|_| "client charm replay panicked")?
}
