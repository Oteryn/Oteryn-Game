use oteryn_client::play::{PlayLink, play_channel, run_session};
use oteryn_client_ui::chat::NoticeScope;
use oteryn_client_ui::quick_loot::Action;
use oteryn_protocol_oteryn::{self as wire, quick_loot::*};
use oteryn_session::{Admission, Recovery, Session, read_frame, write_frame};
use std::time::Duration;
use tokio::io::DuplexStream;

type Error = Box<dyn std::error::Error + Send + Sync>;
const DEADLINE: Duration = Duration::from_secs(5);
const CAPS: &[u32] = &[CAPABILITY_QUICK_LOOT_V1];

// CommandResult payload from a partial run, in corpse order: taken, skipped, taken.
// Keep the bytes independent of the loot result encoder used by the server.
const PARTIAL_LOOT: &[u8] = &[
    10, 20, 10, 16, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 16, 1, 10, 18, 10, 16, 2, 2, 2,
    2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 10, 20, 10, 16, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3,
    3, 3, 3, 16, 1,
];

fn id(marker: u8) -> [u8; 16] {
    let mut bytes = [marker; 16];
    bytes[6] = 0x70;
    bytes[8] = 0x80;
    bytes
}

async fn snapshot(peer: &mut DuplexStream, generation: u64, sequence: u64) -> Result<(), Error> {
    let spatial =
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
        generation,
        generation,
        sequence,
        &[
            wire::DomainSnapshot {
                domain_id: 1,
                revision: 1,
                snapshot_type: 1,
                payload: &spatial,
            },
            wire::DomainSnapshot {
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

async fn wait_for(mut condition: impl FnMut() -> bool) -> Result<(), Error> {
    tokio::time::timeout(DEADLINE, async {
        while !condition() {
            tokio::task::yield_now().await;
        }
    })
    .await?;
    Ok(())
}

async fn request(
    peer: &mut DuplexStream,
    action: QuickLootAction,
    id: u64,
) -> Result<QuickLootRequest, Error> {
    let bytes = read_frame(peer).await?;
    let envelope = wire::decode_wire_envelope(&bytes)?;
    let command = envelope.client_command(2)?;
    assert_eq!(command.command_id, id);
    assert_eq!(command.command_type, COMMAND_TYPE_QUICK_LOOT);
    let request =
        decode_quick_loot_request(command.payload).map_err(|error| format!("{error:?}"))?;
    assert_eq!(request.action, action);
    Ok(request)
}

fn notices(link: &PlayLink) -> String {
    let chat = link.chat_panel();
    let console = chat.console;
    console
        .notices
        .scoped_text(console.filters, console.display, NoticeScope::LootOnly)
}

async fn replay_on_replacement_connection() -> Result<(), Error> {
    let session_id = wire::GameSessionId::decode(&id(1))?;
    let (client, mut peer) = tokio::io::duplex(64 * 1024);
    let initial_peer = async {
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
        snapshot(&mut peer, 1, 1).await
    };
    let (session, first) = tokio::join!(
        Session::admit(
            client,
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: wire::CharacterId::decode(&id(4))?,
                admission_material: b"quick-loot-admission",
                client_build_id: "quick-loot-replay",
                supported_capabilities: CAPS,
                deadline: DEADLINE,
            }
        ),
        initial_peer,
    );
    first?;
    let previous = session?.disconnect();
    drop(peer);

    let (client, mut peer) = tokio::io::duplex(64 * 1024);
    let replacement_peer = async {
        let bytes = read_frame(&mut peer).await?;
        let envelope = wire::decode_wire_envelope(&bytes)?;
        let resume = envelope.client_resume()?;
        assert_eq!(resume.game_session_id, session_id);
        assert_eq!(resume.last_applied_server_sequence, 1);
        write_frame(
            &mut peer,
            &wire::encode_server_resume_accepted(&wire::ServerResumeAcceptedValue {
                game_session_id: session_id,
                connection_generation: 2,
                current_server_sequence: 2,
                next_command_id: 1,
                schema_revision: 1,
                selected_capabilities: CAPS,
            })?,
        )
        .await?;
        snapshot(&mut peer, 2, 2).await
    };
    let (resumed, replacement) = tokio::join!(
        Session::resume(
            client,
            previous,
            Recovery {
                reconnect_material: b"quick-loot-recovery",
                schema_revision: 1,
                client_build_id: "quick-loot-replay",
                deadline: DEADLINE,
                appearance_items: None,
            }
        ),
        replacement_peer,
    );
    replacement?;
    let (link, commands, outbox) = play_channel();
    let task = tokio::spawn(run_session(resumed?, commands, outbox));
    wait_for(|| link.quick_loot_panel().selected).await?;

    assert!(link.quick_loot_action(Action::LootAll));
    request(&mut peer, QuickLootAction::LootAll, 1).await?;
    write_frame(
        &mut peer,
        &wire::encode_command_result(2, 3, 1, wire::CommandStatus::Accepted, PARTIAL_LOOT)?,
    )
    .await?;
    wait_for(|| link.quick_loot_panel().pending.is_none()).await?;
    let expected = QuickLootResult {
        items: vec![
            QuickLootItemResult {
                item: [1; 16],
                accepted: true,
            },
            QuickLootItemResult {
                item: [2; 16],
                accepted: false,
            },
            QuickLootItemResult {
                item: [3; 16],
                accepted: true,
            },
        ],
        committed_corpse_count: None,
    };
    assert_eq!(link.quick_loot_panel().result, Some(expected));
    let first_notice = notices(&link);
    assert_eq!(first_notice.matches("[Loot]").count(), 1);
    assert!(first_notice.contains("Looted 2 of 3 items"));

    let destination = Action::Destination {
        category: Some(QuickLootCategory::Gold),
        recipient: QuickLootRecipient::Container,
        id: Some(id(5)),
        fallback: true,
    };
    assert!(link.quick_loot_action(destination.clone()));
    let assignment = request(&mut peer, QuickLootAction::Assign, 2).await?;
    assert_eq!(assignment.category, Some(QuickLootCategory::Gold));
    assert_eq!(assignment.recipient, Some(QuickLootRecipient::Container));
    assert_eq!(assignment.recipient_id, Some(id(5)));
    assert!(assignment.fallback_to_main);
    // The replay arrives during an unrelated settings command and cannot settle it.
    let original =
        wire::encode_command_result(2, 3, 1, wire::CommandStatus::Accepted, PARTIAL_LOOT)?;
    write_frame(
        &mut peer,
        &wire::command_replay::encode_duplicate_replay(2, 4, &original)?,
    )
    .await?;
    write_frame(
        &mut peer,
        &wire::encode_command_result(2, 5, 2, wire::CommandStatus::Accepted, &[])?,
    )
    .await?;
    wait_for(|| link.quick_loot_panel().pending.is_none()).await?;
    let panel = link.quick_loot_panel();
    assert_eq!(panel.destinations, [destination]);
    assert_eq!(
        panel.result,
        Some(QuickLootResult {
            items: Vec::new(),
            committed_corpse_count: None
        })
    );
    assert_eq!(notices(&link), first_notice);

    drop(link);
    tokio::time::timeout(DEADLINE, task).await??;
    Ok(())
}

#[test]
fn recorded_partial_loot_replay_on_replacement_connection_keeps_one_notice_and_current_destination()
-> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> Result<(), Error> {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?;
            runtime.block_on(async {
                tokio::time::timeout(DEADLINE * 3, replay_on_replacement_connection()).await?
            })
        })?
        .join()
        .map_err(|_| "quick loot replay thread panicked")?
}
