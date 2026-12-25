use oteryn_client::combat_input::CombatCommand;
use oteryn_client::play::{PlayLink, PlayView, play_channel, run_session};
use oteryn_protocol_oteryn::{self as wire, actor_spell};
use oteryn_session::{Admission, Session, read_frame, write_frame};
use std::time::Duration;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

fn id(seed: u8) -> [u8; 16] {
    [
        seed, 2, 3, 4, 5, 6, 0x70, 8, 0x80, 10, 11, 12, 13, 14, 15, seed,
    ]
}

#[test]
fn f_s13b_native_hud_displays_the_recorded_debit_once_across_a_duplicate_reply() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(replay())
        })?
        .join()
        .map_err(|_| "native HUD replay thread panicked")?
}

async fn replay() -> TestResult {
    let (client, mut peer) = tokio::io::duplex(64 << 10);
    let cast_intent = CAST_INTENT;
    let capture = recorded_frames(SERVER_FRAMES)?;
    let boundary = capture
        .iter()
        .position(|frame| {
            wire::decode_wire_envelope(frame)
                .is_ok_and(|value| value.message_type() == wire::MessageType::SnapshotCommit)
        })
        .ok_or("capture has no committed snapshot")?
        + 1;
    let (snapshot, events) = capture.split_at(boundary);
    let duplicate = events
        .iter()
        .position(|frame| {
            wire::decode_wire_envelope(frame)
                .ok()
                .and_then(|envelope| {
                    (envelope.message_type() == wire::MessageType::CommandResult)
                        .then(|| wire::decode_command_result(envelope.payload()).ok())
                        .flatten()
                })
                .is_some_and(|result| result.status == wire::CommandStatus::DuplicateReplay)
        })
        .ok_or("recording has no duplicate reply")?;
    let (cast, retry) = events.split_at(duplicate);
    let caps = [6];
    let accept = async {
        read_frame(&mut peer).await?;
        let accepted = wire::encode_server_accepted(&wire::ServerAcceptedValue {
            game_session_id: wire::GameSessionId::decode(&id(70))?,
            world_id: wire::WorldId::decode(&id(42))?,
            channel_id: wire::ChannelId::decode(&id(43))?,
            connection_generation: 1,
            current_server_sequence: 0,
            next_command_id: 1,
            schema_revision: 1,
            selected_capabilities: &caps,
        })?;
        write_frame(&mut peer, &accepted).await?;
        for frame in snapshot {
            write_frame(&mut peer, frame).await?;
        }
        Ok::<_, Box<dyn std::error::Error + Send + Sync>>(())
    };
    let (accepted, session) = tokio::join!(
        accept,
        Session::admit(
            client,
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: wire::CharacterId::decode(&id(41))?,
                admission_material: b"recorded-party-cast",
                client_build_id: "native-s13b-replay",
                supported_capabilities: &caps,
                deadline: Duration::from_secs(5),
            }
        )
    );
    accepted?;
    let session = session?;
    let mut view = PlayView::from_join(session.join_snapshot())?;
    let max_mana = session.actor_vitals().ok_or("snapshot vitals")?.max_mana;
    let (link, commands, outbox) = play_channel();
    let task = tokio::spawn(run_session(session, commands, outbox));

    wait_for_view(&mut view, &link, |view| view.actor_vitals().is_some()).await?;
    assert_eq!(view.actor_vitals().ok_or("HUD vitals")?.mana, 150);
    assert!(view.hud_status().contains(&format!("MP 150/{max_mana}")));
    let intent = wire::decode_wire_envelope(cast_intent)?.client_command(1)?;
    let spell = actor_spell::decode_spell_cast_intent(intent.payload)
        .map_err(|error| format!("{error:?}"))?
        .spell;
    link.request_combat(CombatCommand::Cast(spell));
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(5), read_frame(&mut peer)).await??,
        cast_intent
    );
    for frame in cast {
        write_frame(&mut peer, frame).await?;
    }
    wait_for_view(&mut view, &link, |view| {
        view.combat_status().contains("Spell cast")
    })
    .await?;
    assert_eq!(view.actor_vitals().ok_or("HUD vitals after cast")?.mana, 75);
    let paid = *view.actor_vitals().ok_or("paid HUD vitals")?;
    assert!(view.hud_status().contains(&format!("MP 75/{max_mana}")));

    link.request_combat(CombatCommand::Cast(spell));
    let frame = tokio::time::timeout(Duration::from_secs(5), read_frame(&mut peer)).await??;
    let command = wire::decode_wire_envelope(&frame)?.client_command(1)?;
    assert_eq!(command.command_id, 2);
    assert_eq!(command.payload, intent.payload);
    for frame in retry {
        write_frame(&mut peer, frame).await?;
    }
    let duplicate_frame = retry.last().ok_or("duplicate reply frame")?;
    let sequence = wire::decode_wire_envelope(duplicate_frame)?.server_sequence();
    // This follow-up closes command 2 after the session has consumed the
    // recorded duplicate reply for command 1.
    write_frame(
        &mut peer,
        &wire::encode_command_result(
            1,
            sequence + 1,
            2,
            wire::CommandStatus::Accepted,
            &actor_spell::encode_spell_cast_result(actor_spell::SpellCastDisposition::CoolingDown),
        )?,
    )
    .await?;
    wait_for_view(&mut view, &link, |view| {
        view.combat_status().contains("Spell is cooling down")
    })
    .await?;
    assert_eq!(view.actor_vitals(), Some(&paid));
    assert!(view.hud_status().contains(&format!("MP 75/{max_mana}")));
    task.abort();
    Ok(())
}

async fn wait_for_view(
    view: &mut PlayView,
    link: &PlayLink,
    ready: impl Fn(&PlayView) -> bool,
) -> TestResult {
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            view.tick(link).map_err(|error| format!("{error:?}"))?;
            if ready(view) {
                return Ok(());
            }
            tokio::task::yield_now().await;
        }
    })
    .await?
}

fn recorded_frames(mut unread: &[u8]) -> TestResult<Vec<&[u8]>> {
    let mut frames = Vec::new();
    while !unread.is_empty() {
        let (length, suffix) = unread
            .split_at_checked(4)
            .ok_or("incomplete frame length")?;
        let length = usize::try_from(u32::from_be_bytes(length.try_into()?))?;
        let (frame, remainder) = suffix
            .split_at_checked(length)
            .ok_or("incomplete wire frame")?;
        frames.push(frame);
        unread = remainder;
    }
    Ok(frames)
}

// Original generation-1 transport bytes from the PostgreSQL lost-reply case, with field 16
// carrying the admitted GameSession id `id(70)` from the accepted frame.
const CAST_INTENT: &[u8] = &[
    0x08, 0x07, 0x10, 0x01, 0x22, 0x1d, 0x08, 0x01, 0x10, 0x03, 0x22, 0x04, 0x08, 0x48, 0x10, 0x01,
    0x82, 0x01, 0x10, 0x46, 0x02, 0x03, 0x04, 0x05, 0x06, 0x70, 0x08, 0x80, 0x0a, 0x0b, 0x0c, 0x0d,
    0x0e, 0x0f, 0x46,
];
const SERVER_FRAMES: &[u8] = &[
    0x00, 0x00, 0x00, 0x0d, 0x08, 0x0b, 0x10, 0x01, 0x22, 0x07, 0x08, 0x01, 0x10, 0x01, 0x18, 0xce,
    0x01, 0x00, 0x00, 0x00, 0xda, 0x08, 0x0c, 0x10, 0x01, 0x22, 0xd3, 0x01, 0x08, 0x01, 0x1a, 0xce,
    0x01, 0x0a, 0xa9, 0x01, 0x08, 0x01, 0x10, 0x01, 0x18, 0x02, 0x22, 0xa0, 0x01, 0x0a, 0x20, 0x51,
    0x22, 0xeb, 0xb7, 0x9f, 0x74, 0x45, 0xcd, 0xfc, 0xf0, 0xab, 0xc3, 0xd4, 0x3a, 0xa2, 0x9b, 0xef,
    0x08, 0xfb, 0xc0, 0x0b, 0x45, 0x46, 0x91, 0x6b, 0xd3, 0xa3, 0x93, 0x8d, 0xcf, 0x32, 0xbf, 0x12,
    0x04, 0x08, 0x02, 0x18, 0x0e, 0x1a, 0x10, 0x34, 0x3a, 0xde, 0x02, 0x83, 0x5b, 0x9c, 0x63, 0x1d,
    0x3f, 0xff, 0xc2, 0xf3, 0xe1, 0x25, 0xd6, 0x22, 0x20, 0x08, 0x01, 0x12, 0x10, 0x34, 0x3a, 0xde,
    0x02, 0x83, 0x5b, 0x9c, 0x63, 0x1d, 0x3f, 0xff, 0xc2, 0xf3, 0xe1, 0x25, 0xd6, 0x18, 0x01, 0x22,
    0x04, 0x08, 0x02, 0x18, 0x0e, 0x28, 0x03, 0x38, 0x64, 0x22, 0x20, 0x08, 0x01, 0x12, 0x10, 0x7d,
    0x26, 0xb3, 0x55, 0x3d, 0x5e, 0x2a, 0x18, 0xc0, 0x83, 0x89, 0x0d, 0xcf, 0x21, 0x10, 0xf2, 0x18,
    0x01, 0x22, 0x04, 0x08, 0x02, 0x18, 0x0e, 0x28, 0x03, 0x38, 0x64, 0x22, 0x20, 0x08, 0x01, 0x12,
    0x10, 0x97, 0xad, 0xcb, 0xa8, 0xac, 0x5d, 0x83, 0x4b, 0x24, 0x18, 0x61, 0x67, 0xeb, 0x19, 0xa8,
    0xd1, 0x18, 0x01, 0x22, 0x04, 0x08, 0x02, 0x18, 0x0e, 0x28, 0x03, 0x38, 0x64, 0x0a, 0x06, 0x08,
    0x02, 0x18, 0x01, 0x22, 0x00, 0x0a, 0x18, 0x08, 0x03, 0x10, 0x02, 0x18, 0x01, 0x22, 0x10, 0x08,
    0xd1, 0x08, 0x10, 0xd1, 0x08, 0x18, 0x96, 0x01, 0x20, 0xf2, 0x07, 0x28, 0x64, 0x38, 0x01, 0x00,
    0x00, 0x00, 0x08, 0x08, 0x0d, 0x10, 0x01, 0x22, 0x02, 0x08, 0x01, 0x00, 0x00, 0x00, 0x10, 0x08,
    0x08, 0x10, 0x01, 0x18, 0x01, 0x22, 0x08, 0x08, 0x01, 0x10, 0x01, 0x2a, 0x02, 0x08, 0x01, 0x00,
    0x00, 0x00, 0x21, 0x08, 0x09, 0x10, 0x01, 0x18, 0x02, 0x22, 0x19, 0x08, 0x03, 0x10, 0x02, 0x18,
    0x03, 0x20, 0x01, 0x2a, 0x0f, 0x08, 0xd1, 0x08, 0x10, 0xd1, 0x08, 0x18, 0x4b, 0x20, 0xf2, 0x07,
    0x28, 0x64, 0x38, 0x01, 0x00, 0x00, 0x00, 0x10, 0x08, 0x08, 0x10, 0x01, 0x18, 0x03, 0x22, 0x08,
    0x08, 0x01, 0x10, 0x03, 0x2a, 0x02, 0x08, 0x01,
];
