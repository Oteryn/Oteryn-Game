use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::foundation::GameSessionId;
use crate::gameplay_transport::{connection::FreshAdmissionAuthority, guild_chat::wire};
use oteryn_protocol_oteryn::chat::{
    ChatDisposition, ChatIntent, ChatIntentResult, ChatSpeechMode, encode_chat_intent,
};
use std::sync::atomic::Ordering;

#[test]
fn local_speech_refuses_bad_input_and_enforces_yell_and_staff_gates() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            run(async |admin| {
                let harness =
                    Harness::create_with_admission_seed(admin, "s18_refusals", true, false).await?;
                prepare_current_session(&harness).await?;
                let seal = harness.recovery.seal_current().map_err(debug)?;
                let authority = harness.root.open_character_authority(&seal).await.map_err(debug)?;
                let deps = Dependencies::new()?;
                let premium = super::qengine_endgame_stories_fixtures::current_premium(&harness).await?;
                let mut owner = deps.owner(&harness, &authority);
                owner.premium_coordinator = Some(&premium);
                let clock = &owner.states.test_owner_time;
                clock.store(1, Ordering::Relaxed);
                let session = deps.admitted.game_session_id;
                let payload = encode_chat_intent(&ChatIntent::Say {
                    mode: ChatSpeechMode::Say,
                    text: "ordinary speech".into(),
                })
                .map_err(debug)?;

                owner.prepare_chat(session).await.map_err(debug)?;
                let (listener, listener_actor) = {
                    let mut runtime = owner.runtime.lock().await;
                    let listener = GameSessionId::decode(&id(51)).map_err(debug)?;
                    let reservation = runtime.reserve_fresh_session(listener).map_err(debug)?;
                    let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
                    runtime.initialize_first_entry_position(actor).map_err(debug)?;
                    (listener, actor)
                };
                let listener = super::AdmittedSession {
                    game_session_id: listener,
                    runtime_actor: Some(listener_actor),
                    ..deps.admitted
                };
                owner.states.chat.admit(listener.game_session_id, "Listener", owner.owner_now());

                let dispatch = async |admitted, actor, command_id, payload: &[u8]| {
                    let (result, spell) = wire::dispatch(&owner, admitted, actor, command_id, payload)
                        .await
                        .map_err(|()| "wire rejected a valid speech payload")?
                        .ok_or("speech completion missing")?;
                    assert!(spell.is_none());
                    Ok::<_, Box<dyn std::error::Error>>(result)
                };
                assert_eq!(
                    dispatch(deps.admitted, deps.actor, 1, &payload).await?,
                    ChatIntentResult {
                        disposition: ChatDisposition::Rejected,
                        wait_seconds: 0,
                    }
                );
                assert!(owner.chat_next_bound(listener, &mut 64).await.is_none());

                owner.runtime.lock().await.initialize_first_entry_position(deps.actor).map_err(debug)?;
                let missing_chat = super::AdmittedSession {
                    game_session_id: GameSessionId::decode(&id(52)).map_err(debug)?,
                    ..deps.admitted
                };
                assert_eq!(
                    dispatch(missing_chat, deps.actor, 2, &payload).await?,
                    ChatIntentResult {
                        disposition: ChatDisposition::ChatUnavailable,
                        wait_seconds: 0,
                    }
                );
                assert!(owner.chat_next_bound(listener, &mut 64).await.is_none());

                assert!(
                    wire::dispatch(&owner, deps.admitted, deps.actor, 3, &payload[..1])
                        .await
                        .is_err(),
                    "a truncated speech intent has no decoded completion"
                );

                assert!(owner.chat_next_bound(listener, &mut 64).await.is_none());

                // The same bytes deliver after both speech prerequisites are present.
                assert_eq!(
                    dispatch(deps.admitted, deps.actor, 4, &payload).await?,
                    ChatIntentResult { disposition: ChatDisposition::Ok, wait_seconds: 0 }
                );
                let line = owner.chat_next_bound(listener, &mut 64).await;
                assert!(matches!(line, Some(oteryn_protocol_oteryn::chat::ChatLine::Local {
                    speaker_name, mode: ChatSpeechMode::Say, text, ..
                }) if speaker_name == "Fixture Hero" && text == "ordinary speech"));
                owner.chat_delivered(listener.game_session_id).await;
                assert!(owner.chat_next_bound(listener, &mut 64).await.is_none());

                let yell = encode_chat_intent(&ChatIntent::Say {
                    mode: ChatSpeechMode::Yell,
                    text: "over here".into(),
                }).map_err(debug)?;

                // Tibia manual controls_communication §4.2.2 (capture 2026-09-28): free level 20.
                // CHAT-0 §6 applies the delivered Premium gate.
                // Crystal 201189f8 src/game/game.cpp:6841–6857 pins the level-1 ban and 30 s.
                for (command, now, level, disposition, wait_seconds) in [
                    (5, 1, 19, ChatDisposition::LevelTooLow, 0),
                    (6, 2_500_001, 20, ChatDisposition::Ok, 0),
                    (7, 2_500_001, 20, ChatDisposition::Exhausted, 30),
                    (8, 32_500_000, 20, ChatDisposition::Exhausted, 1),
                    (9, 32_500_001, 20, ChatDisposition::Ok, 0),
                ] {
                    clock.store(now, Ordering::Relaxed);
                    owner.states.chat.admit_level(session, level);
                    assert_eq!(
                        dispatch(deps.admitted, deps.actor, command, &yell).await?,
                        ChatIntentResult { disposition, wait_seconds },
                        "free level {level} at {now} µs"
                    );
                    assert_yell_egress(&owner, listener, disposition == ChatDisposition::Ok).await;
                }

                owner.admit_premium(id(40), session);
                assert!(owner.session_premium_gate(session).await.premium_current());
                for (command, now, level, disposition) in [
                    (10, 62_500_001, 1, ChatDisposition::LevelTooLow),
                    (11, 65_000_001, 2, ChatDisposition::Ok),
                ] {
                    clock.store(now, Ordering::Relaxed);
                    owner.states.chat.admit_level(session, level);
                    assert_eq!(
                        dispatch(deps.admitted, deps.actor, command, &yell).await?,
                        ChatIntentResult { disposition, wait_seconds: 0 },
                        "Premium level {level}"
                    );
                    assert_yell_egress(&owner, listener, disposition == ChatDisposition::Ok).await;
                }

                install_staff_mute(&harness, &owner, session).await?;
                for (command, speech) in [(12, &payload), (13, &yell)] {
                    assert_eq!(
                        dispatch(deps.admitted, deps.actor, command, speech).await?,
                        ChatIntentResult { disposition: ChatDisposition::Muted, wait_seconds: 60 }
                    );
                    assert!(owner.chat_next_bound(listener, &mut 64).await.is_none());
                }

                drop(owner);
                drop(authority);
                drop(seal);
                harness.cleanup().await?;
                println!("POSTGRES_CASE_COMPLETED local_speech_refuses_bad_input_and_enforces_yell_and_staff_gates");
                Ok(())
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "S18 refusal case panicked")??;
    Ok(())
}

async fn assert_yell_egress(
    owner: &super::ComposedFreshAdmission<'_, '_, '_>,
    listener: super::AdmittedSession,
    accepted: bool,
) {
    if accepted {
        let line = owner.chat_next_bound(listener, &mut 64).await;
        assert!(
            matches!(line, Some(oteryn_protocol_oteryn::chat::ChatLine::Local {
            speaker_name, mode: ChatSpeechMode::Yell, text, ..
        }) if speaker_name == "Fixture Hero" && text == "OVER HERE")
        );
        owner.chat_delivered(listener.game_session_id).await;
    }
    assert!(owner.chat_next_bound(listener, &mut 64).await.is_none());
}

async fn install_staff_mute(
    harness: &Harness,
    owner: &super::ComposedFreshAdmission<'_, '_, '_>,
    session: GameSessionId,
) -> TestResult {
    use super::staff_fixtures::{Signing, canonical, hex};
    use crate::durability::staff::rules::Action;
    use crate::gameplay_transport::{character_gameplay_fence, staff::test_clock};

    let signing = Signing::new()?;
    signing.bootstrap(harness).await?;
    let fence = character_gameplay_fence::current_once(owner, session, false)
        .await?
        .ok_or("staff target fence")?
        .item_fence();
    let now = u64::try_from(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_millis(),
    )?;
    let mute = signing.request(
        2,
        &signing.config.newest_activation_sha256,
        120,
        now,
        Action::Mute {
            character_id: hex(fence.character_id.as_bytes()),
            duration_ms: "60000".into(),
        },
    );
    let envelope = signing.sign(&canonical(&mute)?, false)?;
    test_clock::set(Some((now, now)));
    let result = owner
        .root
        .submit_staff(
            owner.character,
            owner.holder,
            fence,
            envelope,
            false,
            || test_clock::get().flatten(),
        )
        .await?
        .ok_or("staff mute did not commit")?;
    assert_eq!(
        oteryn_protocol_oteryn::staff::decode_result(&result)?.disposition,
        1
    );
    Ok(())
}
