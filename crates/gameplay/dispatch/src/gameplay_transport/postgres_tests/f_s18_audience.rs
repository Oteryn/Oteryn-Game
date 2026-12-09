use super::e2e_eqp_wire::{disconnected, read_result, read_snapshot_body, send_command};
use super::fixture::{Harness, debug, fence, id, join_two, run};
use super::{AdmittedSession, Dependencies, TestResult, prepare_current_session};
use crate::foundation::{GameSessionId, MovementLocalPosition};
use crate::gameplay_transport::{
    capabilities::SelectedCapabilities,
    connection::{FirstEntryOutcome, FreshAdmissionAuthority, IDLE_LIVENESS, serve_admitted},
    tcp_tls::read_frame,
};
use chat::{ChatDisposition, ChatIntent, ChatIntentResult, ChatLine, ChatSpeechMode};
use oteryn_gameplay_content::content::channel_content_pin::ChannelContentPin;
use oteryn_protocol_oteryn::{self as wire, CommandStatus, MessageType, chat};
use std::{sync::atomic::Ordering, time::Duration};
use tokio::io::{AsyncWriteExt, DuplexStream};

const WORDS: &str = "Meet here";
const UPPER: &str = "MEET HERE";

#[test]
fn say_whisper_and_yell_reach_the_exact_audience_with_recipient_specific_text() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new().stack_size(64 << 20).spawn(|| {
        run(async |admin| {
            let harness = Harness::create_with_admission_seed(admin, "s18_audience", true, false).await?;
            prepare_current_session(&harness).await?;
            let seal = harness.recovery.seal_current().map_err(debug)?;
            let authority = harness.root.open_character_authority(&seal).await.map_err(debug)?;
            let world = fence(1)?.runtime_scope.world_id();

            // Crystal 201189f8 src/game/game.cpp:6821–6833 (Whisper) and
            // :6941–6957 (viewport selection), src/map/map_const.hpp:20–21
            // (8 × 6), and src/map/spectators.cpp:100–116,157–159 (Yell floors and offset).
            let audience = [
                ((1, 1, 7), [Some(WORDS), Some(WORDS), Some(UPPER)]),
                ((8, 6, 7), [Some(WORDS), Some("pspsps"), Some(UPPER)]),
                ((9, 6, 7), [None, None, Some(UPPER)]),
                ((8, 7, 7), [None, None, Some(UPPER)]),
                ((16, 12, 9), [None, None, Some(UPPER)]),
                ((17, 12, 9), [None, None, None]),
                ((16, 13, 9), [None, None, None]),
                ((0, 0, 10), [None, None, None]),
                ((0, 0, 8), [None, None, Some(UPPER)]),
            ];
            let deps = Dependencies::with_content_and_capacity(
                ChannelContentPin::test(world),
                crate::content::qualify_native_entry_room(world).map_err(debug)?,
                crate::spell::cast::v1_spell_book().map_err(debug)?,
                audience.len() + 1,
            )?;
            let owner = deps.owner(&harness, &authority);
            owner.states.test_owner_time.store(1, Ordering::Relaxed);
            let mut speaker = deps.admitted;
            speaker.first_entry = FirstEntryOutcome::Positioned;
            speaker.continuity.selected_capabilities =
                SelectedCapabilities::select(owner.offered_capabilities(), &[6, 7])
                    .ok_or("chat capabilities")?;
            let (current, _) = super::FreshAdmissionStore::from_root(harness.root.clone())
                .current_session_at(speaker.game_session_id).await?;
            speaker.item_fence = crate::gameplay_transport::item_fence_of(current);
            owner.prepare_chat(speaker.game_session_id).await.map_err(debug)?;
            owner.states.chat.admit_level(speaker.game_session_id, 20);

            let listeners = {
                let mut runtime = owner.runtime.lock().await;
                runtime.initialize_pinned_test_position(deps.actor, MovementLocalPosition { x: 100, y: 100, floor: 7 }).map_err(debug)?;
                let mut listeners = Vec::new();
                for (index, ((x, y, floor), expected)) in audience.into_iter().enumerate() {
                    let session = GameSessionId::decode(&id(60 + u8::try_from(index)?)).map_err(debug)?;
                    let reservation = runtime.reserve_fresh_session(session).map_err(debug)?;
                    let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
                    runtime.initialize_pinned_test_position(actor, MovementLocalPosition {
                        x: 100 + x, y: 100 + y, floor,
                    }).map_err(debug)?;
                    owner.states.chat.admit(session, "Listener", owner.owner_now());
                    listeners.push((AdmittedSession {
                        game_session_id: session,
                        runtime_actor: Some(actor),
                        item_fence: None,
                        controller: None,
                        ..speaker
                    }, expected));
                }
                listeners
            };
            let (receiver, _) = listeners[1];
            let (mut speaker_server, mut speaker_client) = tokio::io::duplex(64 * 1024);
            let (mut receiver_server, mut receiver_client) = tokio::io::duplex(64 * 1024);
            let serving = join_two(
                serve_admitted(&mut speaker_server, speaker, &owner, IDLE_LIVENESS),
                serve_admitted(&mut receiver_server, receiver, &owner, IDLE_LIVENESS),
            );
            let driving = async {
                read_snapshot_body(&mut speaker_client, 1).await?;
                read_snapshot_body(&mut receiver_client, 1).await?;
                for (offset, mode) in [ChatSpeechMode::Say, ChatSpeechMode::Whisper, ChatSpeechMode::Yell].into_iter().enumerate() {
                    let command_id = speaker.continuity.next_command_id + u64::try_from(offset)?;
                    let payload = chat::encode_chat_intent(&ChatIntent::Say { mode, text: WORDS.into() }).map_err(debug)?;
                    send_command(&mut speaker_client, 1, command_id, chat::COMMAND_TYPE_CHAT_INTENT, &payload).await?;
                    assert_eq!(
                        chat::decode_chat_intent_result(&read_result(
                            &mut speaker_client, 1, command_id, CommandStatus::Accepted,
                        ).await?).map_err(debug)?,
                        ChatIntentResult { disposition: ChatDisposition::Ok, wait_seconds: 0 },
                    );
                    let expected = listeners[1].1[offset].ok_or("receiver must hear this line")?;
                    assert_line(receiver_line(&mut receiver_client, 1 + u64::try_from(offset)?).await?, mode, expected);
                    for (listener, expected) in &listeners {
                        if listener.game_session_id == receiver.game_session_id {
                            continue;
                        }
                        let line = owner.chat_next_bound(*listener, &mut 64).await;
                        if let Some(text) = expected[offset] {
                            assert_line(line.ok_or("in-range listener got no line")?, mode, text);
                            owner.chat_delivered(listener.game_session_id).await;
                        } else {
                            assert_eq!(line, None, "out-of-range listener heard {mode:?}");
                        }
                        assert!(owner.chat_next_bound(*listener, &mut 64).await.is_none());
                    }
                }
                let command_id = speaker.continuity.next_command_id + 3;
                let yell = chat::encode_chat_intent(&ChatIntent::Say {
                    mode: ChatSpeechMode::Yell,
                    text: "Another yell".into(),
                }).map_err(debug)?;
                send_command(&mut speaker_client, 1, command_id, chat::COMMAND_TYPE_CHAT_INTENT, &yell).await?;
                let refused = read_result(&mut speaker_client, 1, command_id, CommandStatus::Accepted).await?;
                assert_eq!(chat::decode_chat_intent_result(&refused).map_err(debug)?,
                    ChatIntentResult { disposition: ChatDisposition::Exhausted, wait_seconds: 30 });
                record_payload("REFUSAL", &refused);

                send_command(&mut speaker_client, 1, command_id + 1, chat::COMMAND_TYPE_CHAT_INTENT, &[0xff]).await?;
                assert!(read_result(&mut speaker_client, 1, command_id + 1, CommandStatus::Rejected).await?.is_empty());
                for (listener, _) in &listeners {
                    assert!(owner.chat_next_bound(*listener, &mut 64).await.is_none());
                }

                speaker_client.shutdown().await?;
                receiver_client.shutdown().await?;
                Ok::<_, Box<dyn std::error::Error>>(())
            };
            let ((sender_end, receiver_end), driven) =
                tokio::time::timeout(Duration::from_secs(20), join_two(serving, driving)).await?;
            driven?;
            disconnected(sender_end, "speech sender")?;
            let receiver = disconnected(receiver_end, "speech receiver")?;
            assert_eq!(receiver.continuity.chat_revision, 4);
            assert!(owner.chat_next_bound(receiver, &mut 64).await.is_none());

            drop(owner);
            drop(authority);
            drop(seal);
            harness.cleanup().await?;
            println!("POSTGRES_CASE_COMPLETED say_whisper_and_yell_reach_the_exact_audience_with_recipient_specific_text");
            Ok(())
        }).map_err(|error| error.to_string())
    })?.join().map_err(|_| "S18 audience case panicked")??;
    Ok(())
}

async fn receiver_line(client: &mut DuplexStream, base_revision: u64) -> TestResult<ChatLine> {
    loop {
        let frame = read_frame(client).await?;
        let envelope = wire::decode_wire_envelope(&frame)?;
        if envelope.message_type() == MessageType::StateDelta {
            let delta = wire::decode_state_delta(envelope.payload())?;
            if delta.domain_id == chat::STATE_DOMAIN_CHAT {
                assert_eq!(delta.delta_type, chat::DELTA_TYPE_CHAT_LINE_V1);
                assert_eq!(delta.base_revision, base_revision);
                assert_eq!(delta.new_revision, base_revision + 1);
                record_payload("LINE", delta.payload);
                return chat::decode_chat_line(delta.payload).map_err(debug);
            }
        }
    }
}

fn assert_line(line: ChatLine, mode: ChatSpeechMode, text: &str) {
    assert!(matches!(line, ChatLine::Local {
        speaker_name, text: heard, mode: heard_mode, position, ..
    } if speaker_name == "Fixture Hero" && heard == text && heard_mode == mode
        && (position.x, position.y, position.floor) == (100, 100, 7)));
}

/// Regenerate the frozen native client fixture from the live server's typed wire payloads.
fn record_payload(kind: &str, payload: &[u8]) {
    if std::env::var_os("OTERYN_TEST_RECORD_S18").is_some() {
        println!("S18_RECORD_{kind} {payload:?}");
    }
}
