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
    let capture_path = std::path::PathBuf::from(
        std::env::var_os("F_S13B_CAPTURE")
            .ok_or("F_S13B_CAPTURE must name the dispatch recording")?,
    );
    let recording = std::fs::read(&capture_path)?;
    let cast_intent = std::fs::read(capture_path.with_extension("intent"))?;
    let capture = recorded_frames(&recording)?;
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
            game_session_id: wire::GameSessionId::decode(&id(50))?,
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
    let intent = wire::decode_wire_envelope(&cast_intent)?.client_command(1)?;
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
