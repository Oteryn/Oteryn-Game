//! Replay recipient domain-12 frames through Session and the production play tab.
use oteryn_client::play::{PlayLink, play_channel, run_session};
use oteryn_protocol_oteryn::{
    ChannelId, CommandStatus, DomainSnapshot, GameSessionId, ServerAcceptedValue, WorldId, chat,
    decode_wire_envelope, encode_command_result, encode_server_accepted,
    encode_single_chunk_snapshot,
    party::{COMMAND_TYPE_PARTY_QUERY, PartyDisposition, PartyResult, encode_party_result},
    world_spatial::{ActorPosition, StepDirection},
    world_spatial_entities::{
        EntityDetail, EntityKind, EntityRef, SNAPSHOT_TYPE_WORLD_SPATIAL_ENTITIES_V2,
        WorldSpatialEntitiesSnapshot, WorldSpatialEntity, encode_world_spatial_entities_snapshot,
    },
};
use oteryn_session::{Admission, CharacterId, ChatLine, Session, read_frame, write_frame};
use std::time::Duration;

type TestResult = Result<(), Box<dyn std::error::Error + Send + Sync>>;

const SELECTED: &[u32] = &[6, 7, 42, 240];
const DEADLINE: Duration = Duration::from_secs(5);
// Full recipient StateDelta envelopes, with party history separated by a replacement snapshot.
const BEFORE_RECONNECT: &[u8] = &[
    8, 42, 16, 1, 24, 41, 34, 33, 8, 12, 16, 1, 24, 2, 32, 1, 42, 23, 8, 7, 34, 3, 65, 100, 97, 58,
    14, 112, 114, 101, 118, 105, 111, 117, 115, 32, 103, 114, 111, 117, 112,
];
const UNRELATED_CHAT: &[u8] = &[
    8, 42, 16, 1, 24, 43, 34, 12, 8, 12, 16, 9, 24, 10, 32, 1, 42, 2, 8, 4,
];
const AFTER_RECONNECT: &[u8] = &[
    8, 42, 16, 1, 24, 44, 34, 32, 8, 12, 16, 10, 24, 11, 32, 1, 42, 22, 8, 7, 34, 3, 65, 100, 97,
    58, 13, 99, 117, 114, 114, 101, 110, 116, 32, 103, 114, 111, 117, 112,
];

fn uuid(marker: u8) -> [u8; 16] {
    [
        1, 0x93, 0x4f, 0x10, 0x7c, 0, 0x70, marker, 0x80, 0x5b, 0x3b, 0x11, 0x22, 0x33, 0x44,
        marker,
    ]
}

fn party_line(text: &str) -> ChatLine {
    ChatLine::Party {
        speaker_name: "Ada".into(),
        text: text.into(),
    }
}

async fn wait_for_line(link: &PlayLink, line: &ChatLine) -> TestResult {
    tokio::time::timeout(DEADLINE, async {
        while !link.chat_party_room_panel().lines.contains(line) {
            tokio::task::yield_now().await;
        }
    })
    .await
    .map_err(|_| {
        format!(
            "waiting for {line:?}: party lines {:?}, chat lines {:?}, event {:?}",
            link.chat_party_room_panel().lines,
            link.chat_panel().lines,
            link.poll()
        )
    })?;
    Ok(())
}

#[test]
fn party_tab_replays_recipient_wire_replaces_history_and_preserves_unsent_draft() -> TestResult {
    run(false)
}

#[test]
fn party_channel_is_unavailable_to_a_character_without_a_party() -> TestResult {
    run(true)
}

fn run(nonmember: bool) -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            oteryn_client_runtime::ClientRuntime::new()?.block_on(scenario(nonmember))?
        })?
        .join()
        .map_err(|_| "party tab scenario panicked")?
}

async fn scenario(nonmember: bool) -> TestResult {
    let (stream, mut peer) = tokio::io::duplex(65_536);
    let admission = Admission {
        appearance_items: None,
        schema_revision: 1,
        character_id: CharacterId::decode(&uuid(4))?,
        admission_material: b"party-chat-wire-recording",
        client_build_id: "party-chat-test",
        supported_capabilities: SELECTED,
        deadline: DEADLINE,
    };
    let position = ActorPosition {
        x: 0,
        y: 0,
        floor: 0,
    };
    let identity = uuid(4);
    let spatial = encode_world_spatial_entities_snapshot(&WorldSpatialEntitiesSnapshot {
        content_generation: [1; 32],
        actor_position: position,
        own_identity: identity,
        entities: vec![WorldSpatialEntity {
            motion: None,
            display_name: None,
            kind: EntityKind::Player,
            entity: EntityRef {
                identity,
                generation: 1,
            },
            position,
            detail: EntityDetail::Actor {
                direction: StepDirection::South,
                appearance_ref: 1,
                health_percent: 100,
            },
        }],
    })
    .map_err(|error| format!("spatial snapshot: {error:?}"))?;
    let rooms = chat::encode_chat_rooms(Default::default());
    let domains = |revision| {
        [
            DomainSnapshot {
                domain_id: 1,
                revision: 1,
                snapshot_type: SNAPSHOT_TYPE_WORLD_SPATIAL_ENTITIES_V2,
                payload: &spatial,
            },
            DomainSnapshot {
                domain_id: 2,
                revision: 1,
                snapshot_type: 1,
                payload: &[],
            },
            DomainSnapshot {
                domain_id: chat::STATE_DOMAIN_CHAT,
                revision,
                snapshot_type: chat::SNAPSHOT_TYPE_CHAT_V1,
                payload: &rooms,
            },
        ]
    };
    let admit = async {
        read_frame(&mut peer).await?;
        write_frame(
            &mut peer,
            &encode_server_accepted(&ServerAcceptedValue {
                game_session_id: GameSessionId::decode(&uuid(1))?,
                world_id: WorldId::decode(&uuid(2))?,
                channel_id: ChannelId::decode(&uuid(3))?,
                connection_generation: 1,
                current_server_sequence: 7,
                next_command_id: 7,
                schema_revision: 1,
                selected_capabilities: SELECTED,
            })?,
        )
        .await?;
        for frame in encode_single_chunk_snapshot(1, 1, 40, &domains(1))? {
            write_frame(&mut peer, &frame).await?;
        }
        Ok::<_, Box<dyn std::error::Error + Send + Sync>>(())
    };
    let (session, _) = tokio::try_join!(
        async { Ok(Session::admit(stream, admission).await?) },
        admit,
    )?;
    let (link, commands, outbox) = play_channel();
    let task = tokio::spawn(run_session(session, commands, outbox));
    if nonmember {
        check_nonmember(&link, &mut peer).await?;
        drop(link);
        tokio::time::timeout(DEADLINE, task).await??;
        return Ok(());
    }

    write_frame(&mut peer, BEFORE_RECONNECT).await?;
    let before = party_line("previous group");
    wait_for_line(&link, &before).await?;
    assert_eq!(link.chat_party_room_panel().lines, vec![before]);

    link.chat_channel_dialog_open();
    let party_tab = link
        .chat_channel_dialog()
        .1
        .iter()
        .position(|caption| caption == "Party Chat")
        .ok_or("negotiated party tab")?;
    link.chat_channel_dialog_select(party_tab);
    assert!(link.chat_channel_dialog_confirm());
    assert!(link.chat_party_room_panel().open);
    link.chat_party_room_text("draft for my party".into());

    // The replacement history starts empty. The new Party line is the only one
    // the recipient was entitled to after the snapshot. An unrelated line shares domain 12.
    for frame in encode_single_chunk_snapshot(1, 2, 42, &domains(9))? {
        write_frame(&mut peer, &frame).await?;
    }
    write_frame(&mut peer, UNRELATED_CHAT).await?;
    write_frame(&mut peer, AFTER_RECONNECT).await?;
    let current = party_line("current group");
    wait_for_line(&link, &current).await?;
    let panel = link.chat_party_room_panel();
    assert_eq!(panel.lines, vec![current]);
    assert_eq!(panel.text, "draft for my party");
    assert!(panel.open);
    assert!(!panel.pending);
    drop(link);
    tokio::time::timeout(DEADLINE, task).await??;
    Ok(())
}

async fn check_nonmember(link: &PlayLink, peer: &mut tokio::io::DuplexStream) -> TestResult {
    tokio::time::timeout(DEADLINE, async {
        while !link.party_panel().selected {
            tokio::task::yield_now().await;
        }
    })
    .await
    .map_err(|_| format!("waiting for Party selection: {:?}", link.poll()))?;
    link.party_request(oteryn_client_ui::party::Intent::Refresh);
    let command = tokio::time::timeout(DEADLINE, read_frame(peer))
        .await
        .map_err(|_| format!("waiting for Party query: {:?}", link.poll()))??;
    let command = decode_wire_envelope(&command)?.client_command(1)?;
    assert_eq!(command.command_type, COMMAND_TYPE_PARTY_QUERY);
    let no_party = PartyResult::refused(PartyDisposition::Ok);
    let payload = encode_party_result(&no_party).map_err(|error| format!("{error:?}"))?;
    write_frame(
        peer,
        &encode_command_result(1, 41, command.command_id, CommandStatus::Accepted, &payload)?,
    )
    .await?;
    tokio::time::timeout(DEADLINE, async {
        while link.party_panel().state.as_ref() != Some(&no_party) {
            tokio::task::yield_now().await;
        }
    })
    .await
    .map_err(|_| format!("waiting for empty Party roster: {:?}", link.poll()))?;
    // Crystal 201189f8 src/creatures/interactions/chat.cpp:626-635,686-695
    // advertises and resolves the Party channel only for a character in a party.
    link.chat_channel_dialog_open();
    assert!(
        !link
            .chat_channel_dialog()
            .1
            .iter()
            .any(|caption| caption == "Party Chat")
    );
    Ok(())
}
