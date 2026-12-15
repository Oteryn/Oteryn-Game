//! Replay both complete S16a sessions from the PostgreSQL dispatch capture.
use super::*;
use oteryn_protocol_oteryn::{cyclopedia_character as stats, logout, npc_service as npc};
use tokio::io::AsyncReadExt;

const CAPABILITIES: &[u32] = &[
    npc::CAPABILITY_NPC_SERVICE_V1,
    crate::CAPABILITY_WORLD_SPATIAL_ENTITIES,
    logout::CAPABILITY_LOGOUT_V1,
    stats::CAPABILITY_CYCLOPEDIA_CHARACTER_V1,
    stats::CAPABILITY_CYCLOPEDIA_CHARACTER_VOCATION_V1,
];
// Authored Oressa placement in placements-00500-00999.json.
const ORESSA: ActorPosition = ActorPosition {
    x: 32064,
    y: 31892,
    floor: 6,
};
// Crystal Player::getExpForLevel(8). The writer provisions the served level threshold.
const LEVEL: u32 = 8;
const XP: u64 = 4200;
const WELCOME: &str = "Welcome. Ask about a vocation when you are ready to choose.";

struct Recording {
    session: GameSessionId,
    world: WorldId,
    channel: ChannelId,
    frames: Vec<u8>,
}

impl Recording {
    fn decode(bytes: &mut &[u8]) -> Result<Self, BoxError> {
        let session = GameSessionId::decode(take(bytes, 16)?)?;
        let world = WorldId::decode(take(bytes, 16)?)?;
        let channel = ChannelId::decode(take(bytes, 16)?)?;
        let length = u32::from_be_bytes(take(bytes, 4)?.try_into()?);
        let frames = take(bytes, usize::try_from(length)?)?.to_vec();
        Ok(Self {
            session,
            world,
            channel,
            frames,
        })
    }
}

fn take<'a>(bytes: &mut &'a [u8], len: usize) -> Result<&'a [u8], BoxError> {
    let (head, tail) = bytes
        .split_at_checked(len)
        .ok_or("truncated S16a capture")?;
    *bytes = tail;
    Ok(head)
}

#[test]
fn e2e_s16a_oressa_vocation_dialogue_replay() -> Result<(), BoxError> {
    let Some(dir) = std::env::var_os("E2E_ALL_CAPTURE_DIR") else {
        // Ordinary unit runs have no live capture. The qualification runner
        // requires this test and supplies the directory for the current run.
        return Ok(());
    };
    std::thread::Builder::new()
        .name("s16a-capture-replay".into())
        .stack_size(64 << 20)
        .spawn(move || replay_file(std::path::Path::new(&dir)))?
        .join()
        .map_err(|_| "S16a replay thread panicked")?
}

fn replay_file(dir: &std::path::Path) -> Result<(), BoxError> {
    let capture = std::fs::read(dir.join("s16a-wire.bin"))?;
    let mut bytes = capture.as_slice();
    let choice = Recording::decode(&mut bytes)?;
    let relog = Recording::decode(&mut bytes)?;
    assert!(bytes.is_empty(), "trailing S16a evidence");
    assert_ne!(
        choice.session, relog.session,
        "relog requires a fresh GameSession"
    );
    assert_eq!((choice.world, choice.channel), (relog.world, relog.channel));

    block_on(async {
        replay(choice, false).await?;
        replay(relog, true).await
    })??;
    println!("S16A_REPLAY_COMPLETE sessions=2");
    Ok(())
}

async fn replay(recording: Recording, relog: bool) -> Result<(), BoxError> {
    let (client, mut peer) = tokio::io::duplex(64 * 1024);
    let sender = tokio::spawn(async move {
        send_recording(&mut peer, recording, if relog { 6 } else { 8 }).await
    });
    let mut session = Session::admit(client, admission_with(CAPABILITIES)?).await?;
    let npc = session
        .world_entities()
        .and_then(|entities| {
            entities
                .iter()
                .find(|entry| entry.kind == EntityKind::Npc && entry.position == ORESSA)
        })
        .map(|entry| entry.entity)
        .ok_or("authored Oressa absent from recorded snapshot")?;
    let expected = ActorPosition {
        x: ORESSA.x - 2,
        y: ORESSA.y - if relog { 1 } else { 2 },
        floor: ORESSA.floor,
    };
    assert_eq!(session.world_spatial().actor_position, expected);

    if relog {
        check_vocation(&mut session, "knight").await?;
        talk(
            &mut session,
            npc,
            "hi",
            npc::NpcIntentDisposition::Ok,
            WELCOME,
        )
        .await?;
        talk(
            &mut session,
            npc,
            "druid",
            npc::NpcIntentDisposition::Ok,
            "Do you wish to become a druid? Say yes to confirm, or no to reconsider.",
        )
        .await?;
        talk(
            &mut session,
            npc,
            "yes",
            npc::NpcIntentDisposition::Rejected,
            "Reach level 8 before making your first vocation choice.",
        )
        .await?;
    } else {
        check_vocation(&mut session, "none").await?;
        assert_eq!(
            session.step(StepDirection::South).await?.disposition,
            StepDisposition::Moved
        );
        talk(
            &mut session,
            npc,
            "hi",
            npc::NpcIntentDisposition::Ok,
            WELCOME,
        )
        .await?;
        talk(
            &mut session,
            npc,
            "knight",
            npc::NpcIntentDisposition::Ok,
            "Do you wish to become a knight? Say yes to confirm, or no to reconsider.",
        )
        .await?;
        check_vocation(&mut session, "none").await?;
        talk(
            &mut session,
            npc,
            "yes",
            npc::NpcIntentDisposition::Ok,
            "Your vocation is now knight.",
        )
        .await?;
    }
    check_vocation(&mut session, "knight").await?;
    rejects_malformed_conversation(&mut session)?;
    assert_eq!(
        session.logout().await?.result,
        Some(logout::LogoutResult::Accepted)
    );
    drop(session);
    sender.await??;
    Ok(())
}

async fn send_recording(
    peer: &mut DuplexStream,
    capture: Recording,
    logout_command: u64,
) -> Result<(), BoxError> {
    // The live probe enters after production admission. Supply the fixture
    // handshake, then deliver the original snapshot, results and deltas intact.
    let bootstrap = read_frame(peer).await?;
    assert_eq!(
        decode_wire_envelope(&bootstrap)?.message_type(),
        MessageType::ClientBootstrap
    );
    write_frame(
        peer,
        &encode_server_accepted(&ServerAcceptedValue {
            game_session_id: capture.session,
            world_id: capture.world,
            channel_id: capture.channel,
            connection_generation: 1,
            current_server_sequence: 0,
            next_command_id: 1,
            schema_revision: 1,
            selected_capabilities: CAPABILITIES,
        })?,
    )
    .await?;

    let mut frames = capture.frames.as_slice();
    let mut next = 1;
    let mut conversations = 0;
    while !frames.is_empty() {
        let len = u32::from_be_bytes(take(&mut frames, 4)?.try_into()?);
        let frame = take(&mut frames, usize::try_from(len)?)?;
        let envelope = decode_wire_envelope(frame)?;
        if envelope.message_type() == MessageType::CommandResult {
            let reply = decode_command_result(envelope.payload())?;
            assert_eq!(reply.command_id, next);
            let sent = read_frame(peer).await?;
            let command = decode_wire_envelope(&sent)?.client_command(1)?;
            assert_eq!(command.command_id, next);
            if next == logout_command {
                assert_eq!(command.command_type, logout::COMMAND_TYPE_LOGOUT_INTENT);
                assert!(frames.is_empty(), "frames after terminal logout");
            }
            next += 1;
        } else if envelope.message_type() == MessageType::StateDelta
            && decode_state_delta(envelope.payload())?.domain_id
                == npc::STATE_DOMAIN_NPC_CONVERSATION
        {
            conversations += 1;
        }
        write_frame(peer, frame).await?;
    }
    assert_eq!(next, logout_command + 1, "incomplete S16a session");
    assert_eq!(
        conversations, 3,
        "S16a requires exactly three dialogue frames per session"
    );
    let mut extra = [0; 1];
    assert_eq!(
        peer.read(&mut extra).await?,
        0,
        "unexpected extra client request"
    );
    Ok(())
}

async fn talk(
    session: &mut Session<DuplexStream>,
    oressa: EntityRef,
    text: &str,
    expected: npc::NpcIntentDisposition,
    line: &str,
) -> Result<(), BoxError> {
    let intent = npc::encode_npc_talk_intent(&npc::NpcTalkIntent {
        npc_actor: oressa,
        text: text.into(),
    })
    .map_err(|error| format!("{error:?}"))?;
    let answer = session
        .gated_command(
            npc::CAPABILITY_NPC_SERVICE_V1,
            npc::COMMAND_TYPE_NPC_TALK_INTENT,
            &intent,
        )
        .await?;
    let status = if expected == npc::NpcIntentDisposition::Ok {
        CommandStatus::Accepted
    } else {
        CommandStatus::Rejected
    };
    assert_eq!(answer.status, status, "Oressa {text}");
    assert_eq!(
        npc::decode_npc_intent_result(&answer.payload).map_err(|error| format!("{error:?}"))?,
        expected
    );
    let deadline = tokio::time::Instant::now() + DEADLINE;
    loop {
        let events = session
            .wait_for_events(deadline.saturating_duration_since(tokio::time::Instant::now()))
            .await?;
        let mut conversations = events.iter().filter_map(|event| match event {
            SessionEvent::NpcConversation(delta) => Some(delta),
            _ => None,
        });
        if let Some(delta) = conversations.next() {
            assert!(conversations.next().is_none(), "duplicate Oressa dialogue");
            assert!(
                delta.server_sequence > answer.server_sequence,
                "stale Oressa dialogue"
            );
            assert_eq!(
                delta.value.open,
                Some((oressa, npc::NpcConversationState::Open))
            );
            assert_eq!(delta.value.lines, [line]);
            return Ok(());
        }
    }
}

async fn check_vocation(session: &mut Session<DuplexStream>, key: &str) -> Result<(), BoxError> {
    let reply = session
        .gated_command(
            stats::CAPABILITY_CYCLOPEDIA_CHARACTER_V1,
            stats::COMMAND_TYPE_CYCLOPEDIA_CHARACTER_TAB,
            &[stats::CharacterTab::GeneralStats as u8, 0, 0, 20],
        )
        .await?;
    assert_eq!(reply.status, CommandStatus::Accepted);
    let bytes = &reply.payload;
    assert_eq!(bytes.len(), 43, "GeneralStats with negotiated vocation");
    assert_eq!(bytes[0], stats::CharacterTab::GeneralStats as u8);
    assert!(bytes[33] <= 1, "invalid vitals flag");
    assert_eq!(u64::from_le_bytes(bytes[1..9].try_into()?), XP);
    assert_eq!(u32::from_le_bytes(bytes[9..13].try_into()?), LEVEL);
    assert_eq!(
        bytes[42],
        stats::vocation_id(key).ok_or("canonical vocation ID")?
    );
    Ok(())
}

fn rejects_malformed_conversation(session: &mut Session<DuplexStream>) -> Result<(), BoxError> {
    session.take_events();
    let (_, revision) = session
        .gated_revisions
        .iter()
        .find(|(domain, _)| *domain == npc::STATE_DOMAIN_NPC_CONVERSATION)
        .copied()
        .ok_or("no applied Oressa conversation")?;
    let sequence = session.last_server_sequence + 1;
    let bad = encode_state_delta(
        1,
        sequence,
        npc::STATE_DOMAIN_NPC_CONVERSATION,
        revision,
        revision + 1,
        npc::DELTA_TYPE_NPC_CONVERSATION_V1,
        &[0xff],
    )?;
    assert!(
        session
            .apply_state_delta(sequence, decode_wire_envelope(&bad)?.payload())
            .is_err()
    );
    assert!(session.take_events().is_empty());
    Ok(())
}

#[test]
fn s16a_below_level_threshold_refuses_choice() -> Result<(), BoxError> {
    use crate::tests::npc_conversation_replay::{built, captured, replay};
    const NPC: [u8; 16] = [0x16; 16];
    let frames = if let Some(dir) = std::env::var_os("E2E_ALL_CAPTURE_DIR") {
        captured("s16a", std::path::Path::new(&dir))?
    } else {
        let open = Some((NPC, 3));
        vec![
            built(
                "hi",
                (41, 4),
                open,
                &["Welcome. Ask about a vocation when you are ready to choose."],
            )?,
            built(
                "druid",
                (43, 5),
                open,
                &["Do you wish to become a druid? Say yes to confirm, or no to reconsider."],
            )?,
            built(
                "yes",
                (45, 6),
                open,
                &["Reach level 8 before making your first vocation choice."],
            )?,
        ]
    };
    assert!(
        frames
            .iter()
            .any(|frame| frame.lines == ["Reach level 8 before making your first vocation choice."]),
        "S16a replay lacks the refused second choice"
    );
    replay("s16a", frames)
}
