use oteryn_client::play::{play_channel, run_session};
use oteryn_client_ui::{npc_dialogue, tutorial_vocation};
use oteryn_session::test_support::wire;
use oteryn_session::{Admission, Session, read_frame, write_frame};
use std::time::Duration;
use tokio::io::DuplexStream;
use wire::{CommandStatus, npc_service as npc, tutorial_vocation as vocation};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

const CAPS: &[u32] = &[
    npc::CAPABILITY_NPC_SERVICE_V1,
    wire::tutorial_notices::CAPABILITY_TUTORIAL_NOTICES_V1,
    vocation::CAPABILITY_TUTORIAL_VOCATION_V1,
];
const DEADLINE: Duration = Duration::from_secs(10);
const NEWHAVEN_OFFER: &[u8] = include_bytes!(
    "../../../crates/client-ui/src/features/0504-tutorial-vocation/fixtures/offer.bin"
);
const NEWHAVEN_SELECTED: &[u8] = include_bytes!(
    "../../../crates/client-ui/src/features/0504-tutorial-vocation/fixtures/selected.bin"
);
// Domain 7 payloads recorded from Dawnport's composed PostgreSQL wire case.
const DAWNPORT_QUOTE: &[u8] = &[
    10, 20, 10, 16, 151, 173, 203, 168, 172, 93, 131, 75, 36, 24, 97, 103, 235, 25, 168, 209, 16,
    1, 16, 1, 26, 72, 68, 111, 32, 121, 111, 117, 32, 119, 105, 115, 104, 32, 116, 111, 32, 98,
    101, 99, 111, 109, 101, 32, 97, 32, 107, 110, 105, 103, 104, 116, 63, 32, 83, 97, 121, 32, 121,
    101, 115, 32, 116, 111, 32, 99, 111, 110, 102, 105, 114, 109, 44, 32, 111, 114, 32, 110, 111,
    32, 116, 111, 32, 114, 101, 99, 111, 110, 115, 105, 100, 101, 114, 46,
];
const DAWNPORT_CONFIRMED: &[u8] = &[
    10, 20, 10, 16, 151, 173, 203, 168, 172, 93, 131, 75, 36, 24, 97, 103, 235, 25, 168, 209, 16,
    1, 16, 1, 26, 28, 89, 111, 117, 114, 32, 118, 111, 99, 97, 116, 105, 111, 110, 32, 105, 115,
    32, 110, 111, 119, 32, 107, 110, 105, 103, 104, 116, 46,
];

#[test]
fn recorded_dawnport_confirmation_replaces_prompt_and_newhaven_selection_dismisses_cards()
-> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            oteryn_client_runtime::ClientRuntime::new()?
                .block_on(async { tokio::time::timeout(DEADLINE, replay()).await? })?
        })?
        .join()
        .map_err(|_| "S16a playback thread panicked")?
}

async fn replay() -> TestResult {
    let (client, mut peer) = tokio::io::duplex(8192);
    let (session, joined) = tokio::join!(
        Session::admit(
            client,
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: wire::CharacterId::decode(&id(4))?,
                admission_material: b"s16a-recorded",
                client_build_id: "s16a-recorded",
                supported_capabilities: CAPS,
                deadline: DEADLINE,
            }
        ),
        join(&mut peer)
    );
    joined?;
    let (link, commands, outbox) = play_channel();
    let runner = tokio::spawn(run_session(session?, commands, outbox));
    while !link.npc_dialogue_panel().selected || !link.tutorial_vocation_panel().selected {
        tokio::task::yield_now().await;
    }

    let quote =
        npc::decode_npc_conversation(DAWNPORT_QUOTE).map_err(|error| format!("{error:?}"))?;
    let (oressa, _) = quote.open.ok_or("recorded Oressa topic")?;
    assert!(link.npc_dialogue_submit(oressa, "knight"));
    let reply = npc::encode_npc_intent_result(npc::NpcIntentDisposition::Ok);
    respond(
        &mut peer,
        1,
        npc::COMMAND_TYPE_NPC_TALK_INTENT,
        &talk_body(oressa, "knight")?,
        &reply,
    )
    .await?;
    let offer = conversation(2, 1, DAWNPORT_QUOTE)?;
    write_frame(&mut peer, &offer).await?;
    while link.npc_dialogue_panel().lines != quote.lines {
        tokio::task::yield_now().await;
    }
    assert!(link.npc_dialogue_reply(oressa, &quote.lines, "yes"));
    respond(
        &mut peer,
        3,
        npc::COMMAND_TYPE_NPC_TALK_INTENT,
        &talk_body(oressa, "yes")?,
        &reply,
    )
    .await?;
    let confirmed = conversation(4, 2, DAWNPORT_CONFIRMED)?;
    write_frame(&mut peer, &confirmed).await?;
    write_frame(&mut peer, &conversation(5, 3, DAWNPORT_CONFIRMED)?).await?;

    // A later notice on the same stream proves both copies reached the
    // feature dispatcher before inspecting the dialogue presentation.
    use wire::tutorial_notices::{
        STATE_DOMAIN_TUTORIAL_NOTICES, TutorialNotice, encode_tutorial_notice,
    };
    let notice =
        encode_tutorial_notice(&TutorialNotice::Hint(2)).map_err(|error| format!("{error:?}"))?;
    write_frame(
        &mut peer,
        &wire::encode_state_delta(1, 6, STATE_DOMAIN_TUTORIAL_NOTICES, 1, 2, 1, &notice)?,
    )
    .await?;
    while link.notices_panel().tutorial.is_empty() {
        tokio::task::yield_now().await;
    }
    let dialogue = link.npc_dialogue_panel();
    assert!(!dialogue.pending);
    assert_eq!(dialogue.target, Some(oressa));
    assert_eq!(
        npc_dialogue::panel_text(&dialogue),
        "Your vocation is now knight."
    );
    assert!(!link.npc_dialogue_reply(oressa, &quote.lines, "yes"));

    link.tutorial_vocation_request(None);
    respond(
        &mut peer,
        7,
        vocation::COMMAND_TYPE_TUTORIAL_VOCATION,
        &[],
        NEWHAVEN_OFFER,
    )
    .await?;
    while link.tutorial_vocation_panel().pending {
        tokio::task::yield_now().await;
    }
    assert_eq!(
        tutorial_vocation::choices(&link.tutorial_vocation_panel()),
        [
            (1, "Knight"),
            (2, "Sorcerer"),
            (3, "Druid"),
            (4, "Paladin"),
            (5, "Monk")
        ]
    );
    link.tutorial_vocation_request(Some(4));
    respond(
        &mut peer,
        8,
        vocation::COMMAND_TYPE_TUTORIAL_VOCATION,
        &[4],
        NEWHAVEN_SELECTED,
    )
    .await?;
    while link.tutorial_vocation_panel().pending {
        tokio::task::yield_now().await;
    }
    let selected = link.tutorial_vocation_panel();
    assert_eq!(
        selected.observation,
        Some(vocation::Observation {
            offered: false,
            chosen: 4
        })
    );
    assert!(tutorial_vocation::choices(&selected).is_empty());
    assert_eq!(selected.feedback, None);
    drop(peer);
    runner.await?;
    Ok(())
}

fn id(value: u8) -> [u8; 16] {
    let mut value = [value; 16];
    value[6] = 0x70;
    value[8] = 0x80;
    value
}

async fn join(peer: &mut DuplexStream) -> TestResult {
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
    let spatial =
        wire::world_spatial::encode_world_spatial(&wire::world_spatial::WorldSpatialObservation {
            content_generation: [7; 32],
            actor_position: wire::world_spatial::ActorPosition {
                x: 100,
                y: 100,
                floor: 7,
            },
        });
    let overlay = wire::world_object::encode_world_object_overlay_snapshot(&[])
        .map_err(|error| format!("{error:?}"))?;
    let empty_npc = npc::encode_npc_conversation(&npc::NpcConversation {
        open: None,
        lines: vec![],
    })
    .map_err(|error| format!("{error:?}"))?;
    let empty_trade =
        npc::encode_npc_trade_window(&Default::default()).map_err(|error| format!("{error:?}"))?;
    for frame in wire::encode_single_chunk_snapshot(
        1,
        1,
        0,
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
            wire::DomainSnapshot {
                domain_id: npc::STATE_DOMAIN_NPC_CONVERSATION,
                revision: 1,
                snapshot_type: 1,
                payload: &empty_npc,
            },
            wire::DomainSnapshot {
                domain_id: npc::STATE_DOMAIN_NPC_TRADE_WINDOW,
                revision: 1,
                snapshot_type: 1,
                payload: &empty_trade,
            },
            wire::DomainSnapshot {
                domain_id: wire::tutorial_notices::STATE_DOMAIN_TUTORIAL_NOTICES,
                revision: 1,
                snapshot_type: 1,
                payload: wire::tutorial_notices::TUTORIAL_NOTICES_SNAPSHOT,
            },
        ],
    )? {
        write_frame(peer, &frame).await?;
    }
    Ok(())
}

fn talk_body(npc_actor: oteryn_session::EntityRef, text: &str) -> TestResult<Vec<u8>> {
    Ok(npc::encode_npc_talk_intent(&npc::NpcTalkIntent {
        npc_actor,
        text: text.into(),
    })
    .map_err(|error| format!("{error:?}"))?)
}

fn conversation(sequence: u64, base: u64, payload: &[u8]) -> TestResult<Vec<u8>> {
    Ok(wire::encode_state_delta(
        1,
        sequence,
        npc::STATE_DOMAIN_NPC_CONVERSATION,
        base,
        base + 1,
        npc::DELTA_TYPE_NPC_CONVERSATION_V1,
        payload,
    )?)
}

async fn respond(
    peer: &mut DuplexStream,
    sequence: u64,
    command_type: u32,
    expected: &[u8],
    reply: &[u8],
) -> TestResult {
    let frame = read_frame(peer).await?;
    let command = wire::decode_wire_envelope(&frame)?.client_command(1)?;
    assert_eq!(
        (command.command_type, command.payload),
        (command_type, expected)
    );
    let result = wire::encode_command_result(
        1,
        sequence,
        command.command_id,
        CommandStatus::Accepted,
        reply,
    )?;
    write_frame(peer, &result).await?;
    Ok(())
}
