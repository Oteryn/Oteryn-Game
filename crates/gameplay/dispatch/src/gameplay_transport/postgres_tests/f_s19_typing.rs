use super::admitted_wire_fixtures;
use super::appearance_change_postgres_fixtures::observer_visibility_tests;
use super::fixture::{Harness, debug, id};
use super::house_transfer_fixtures::{RecoverySource, prepare_owned_session};
use super::kill_reward_e2e_fixtures::scenario_thread::run_async;
use super::party_membership_fixtures::read_live_frame;
use super::{Dependencies, TestResult};
use crate::foundation::{
    AuthenticatedTransportRefV1, CharacterId, CharacterLease, ControlLossMark, GameSessionId,
    MovementLocalPosition,
};
use crate::gameplay_transport::capabilities::{
    BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
};
use crate::gameplay_transport::connection::{
    AdmittedSession, ConnectionEnd, ControlLossResult, FirstEntryOutcome, FreshAdmissionAuthority,
    IDLE_LIVENESS, ResumeAttempt, serve_admitted,
};
use crate::gameplay_transport::tcp_tls::{read_frame, write_frame};
use oteryn_protocol_oteryn::player_typing::{
    CAPABILITY_PLAYER_TYPING_V1, COMMAND_TYPE_PLAYER_TYPING, encode_intent,
};
use oteryn_protocol_oteryn::{
    ClientCommandValue, CommandStatus, MessageType, decode_command_result, decode_snapshot_begin,
    decode_wire_envelope, encode_client_command,
};
use std::time::Duration;
use tokio::io::DuplexStream;

#[test]
fn eligible_observer_sees_start_then_stop_and_duplicate_does_not_republish() -> TestResult {
    run_case(
        "eligible_observer_sees_start_then_stop_and_duplicate_does_not_republish",
        Case::Spectators,
    )
}

#[test]
fn control_lost_author_cannot_publish_typing_to_an_observer() -> TestResult {
    run_case(
        "control_lost_author_cannot_publish_typing_to_an_observer",
        Case::ControlLost,
    )
}

#[test]
fn resumed_author_cannot_republish_from_the_old_generation_and_observer_gets_stop() -> TestResult {
    run_case(
        "resumed_author_cannot_republish_from_the_old_generation_and_observer_gets_stop",
        Case::Reconnect,
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Case {
    Spectators,
    ControlLost,
    Reconnect,
}

fn run_case(name: &'static str, case: Case) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    run_async(async move |admin| {
        let harness = Harness::create_appearance(admin, "f_s19_typing").await?;
        harness.run_case(async |harness| {
            let recovery = RecoverySource::start(harness).await?;
            prepare_owned_session(harness).await?;
            harness.seed_appearance_observer().await?;
            observer_visibility_tests::admit(harness).await?;
            let seal = harness.recovery.seal_current().map_err(debug)?;
            let authority = harness
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let dependencies = Dependencies::new()?;
            let mut owner = dependencies.owner(harness, &authority);
            owner.evidence = &recovery.evidence;
            {
                let mut runtime = dependencies.runtime.lock().await;
                runtime
                    .initialize_first_entry_position(dependencies.actor)
                    .map_err(debug)?;
                runtime
                    .bind_attacker_lease(
                        dependencies.actor,
                        dependencies.admitted.game_session_id,
                        CharacterLease::new(CharacterId::decode(&id(41)).map_err(debug)?, 2)
                            .map_err(debug)?,
                    )
                    .map_err(debug)?;
            }
            dependencies.initialize(&owner).await;
            let observer = observer_visibility_tests::initialize(&dependencies, &owner).await?;
            let store = crate::durability::fresh_admission::FreshAdmissionStore::from_root(
                harness.root.clone(),
            );
            let (current, _) = store
                .current_session_at(dependencies.admitted.game_session_id)
                .await?;
            let mut author = dependencies.admitted;
            author.first_entry = FirstEntryOutcome::Positioned;
            author.item_fence = crate::gameplay_transport::item_fence_of(current);
            author.continuity.selected_capabilities = SelectedCapabilities::select(
                BUNDLE_WORLD_OFFERED_CAPABILITIES,
                &[6, 7, CAPABILITY_PLAYER_TYPING_V1],
            )
            .ok_or("typing capability selection")?;
            let mut recipient = AdmittedSession {
                game_session_id: GameSessionId::decode(&id(110)).map_err(debug)?,
                runtime_actor: Some(observer),
                ..author
            };
            owner.states.command_ingress.admit(author.game_session_id);
            place_observer(&dependencies, recipient, 11).await?;
            let (mut server, mut client) = tokio::io::duplex(1 << 20);
            let serving = async {
                let end = serve_admitted(&mut server, author, &owner, IDLE_LIVENESS).await;
                drop(server);
                end
            };
            let driving = async {
                let mut snapshot_sequence = None;
                loop {
                    let bytes = read_live_frame(&mut client, 1).await?;
                    let frame = decode_wire_envelope(&bytes).map_err(debug)?;
                    match frame.message_type() {
                        MessageType::SnapshotBegin => {
                            snapshot_sequence = Some(
                                decode_snapshot_begin(frame.payload())
                                    .map_err(debug)?
                                    .target_server_sequence,
                            );
                        }
                        MessageType::SnapshotCommit => break,
                        _ => {}
                    }
                }
                owner.player_typing_admit(recipient).await;
                if case == Case::ControlLost {
                    dependencies
                        .runtime
                        .lock()
                        .await
                        .record_control_loss(
                            dependencies.actor,
                            author.game_session_id,
                            ControlLossMark {
                                epoch: 1,
                                grace_deadline: i64::MAX,
                            },
                        )
                        .map_err(debug)?;
                    send(&mut client, author.continuity.next_command_id, true).await?;
                    // The ingress fence closes the connection before the typing route can reply.
                    assert!(!owner.player_typing(author, true).await);
                    loop {
                        match read_frame(&mut client).await {
                            Ok(frame) => assert_ne!(
                                decode_wire_envelope(&frame).map_err(debug)?.message_type(),
                                MessageType::CommandResult,
                            ),
                            Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => break,
                            Err(error) => return Err(error.into()),
                        }
                    }
                    assert_eq!(owner.player_typing_next(recipient).await, None);
                } else {
                    let command = author.continuity.next_command_id;
                    let revision = super::revision(harness).await?;
                    // Crystal 201189f8 src/game/game.cpp:13074-13084 and
                    // src/server/network/protocol/protocolgame.cpp:11314-11323 send
                    // explicit on/off states to eligible spectators with no expiry timer.
                    send(&mut client, command, true).await?;
                    let update = if case == Case::Reconnect {
                        // Observe execution from the recipient and drop the author's
                        // socket with the CommandResult unread and no stop sent.
                        loop {
                            if let Some(update) = owner.player_typing_next(recipient).await {
                                break update;
                            }
                            tokio::task::yield_now().await;
                        }
                    } else {
                        assert_eq!(
                            receive_result(&mut client, command).await?,
                            CommandStatus::Accepted
                        );
                        owner
                            .player_typing_next(recipient)
                            .await
                            .ok_or("observer start")?
                    };
                    assert_eq!(
                        update.speaker.identity,
                        dependencies.actor.placement_identity()
                    );
                    assert!(update.typing);
                    assert_eq!(owner.player_typing_next(recipient).await, None);
                    if case == Case::Reconnect {
                        drop(client);
                        return Ok(Some((
                            update,
                            snapshot_sequence.ok_or("join snapshot sequence")?,
                        )));
                    }

                    send(&mut client, command, false).await?;
                    assert_eq!(
                        receive_result(&mut client, command).await?,
                        CommandStatus::DuplicateReplay
                    );
                    assert_eq!(owner.player_typing_next(recipient).await, None);

                    send(&mut client, command + 1, false).await?;
                    assert_eq!(
                        receive_result(&mut client, command + 1).await?,
                        CommandStatus::Accepted
                    );
                    let stop = owner
                        .player_typing_next(recipient)
                        .await
                        .ok_or("observer stop")?;
                    assert_eq!(stop.speaker, update.speaker);
                    assert!(!stop.typing);

                    // Crystal 201189f8 src/map/map_const.hpp:20-27 and
                    // src/map/spectators.cpp:103-116,157-160,180-184 include x+11
                    // at the same floor and exclude the next tile.
                    place_observer(&dependencies, recipient, 12).await?;
                    send(&mut client, command + 2, true).await?;
                    assert_eq!(
                        receive_result(&mut client, command + 2).await?,
                        CommandStatus::Accepted
                    );
                    assert_eq!(owner.player_typing_next(recipient).await, None);

                    place_observer(&dependencies, recipient, 11).await?;
                    recipient.continuity.selected_capabilities =
                        SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, &[6, 7])
                            .ok_or("chat without typing")?;
                    owner.player_typing_admit(recipient).await;
                    send(&mut client, command + 3, true).await?;
                    assert_eq!(
                        receive_result(&mut client, command + 3).await?,
                        CommandStatus::Accepted
                    );
                    assert_eq!(owner.player_typing_next(recipient).await, None);
                    assert_eq!(super::revision(harness).await?, revision);
                }
                drop(client);
                Ok::<_, Box<dyn std::error::Error>>(None)
            };
            let (end, driven) = tokio::time::timeout(Duration::from_secs(20), async {
                tokio::join!(Box::pin(serving), driving)
            })
            .await?;
            let start = driven?;
            if case == Case::ControlLost {
                assert!(
                    matches!(end, ConnectionEnd::AdmittedThenControlLost(_)),
                    "{end:?}"
                );
            } else {
                let ConnectionEnd::AdmittedThenDisconnected(ended) = end else {
                    return Err(format!("author did not disconnect: {end:?}").into());
                };
                if let Some((start, last_applied_server_sequence)) = start {
                    assert_eq!(
                        owner.lose_control(ended, Duration::ZERO, None).await,
                        ControlLossResult::Recorded,
                    );
                    let token = RecoverySource::token(77)?;
                    let mut resumed = owner
                        .resume(ResumeAttempt {
                            game_session_id: ended.game_session_id,
                            recovery_material: token.as_bytes(),
                            transport: AuthenticatedTransportRefV1::decode(&[77; 16]).map_err(debug)?,
                            last_applied_server_sequence,
                            supported_capabilities: ended.continuity.selected_capabilities.as_slice(),
                        })
                        .await
                        .map_err(debug)?;
                    assert_eq!(resumed.game_session_id, ended.game_session_id);
                    assert_eq!(resumed.continuity.connection_generation, 2);
                    owner.player_typing_admit(resumed).await;
                    assert!(!owner.player_typing(ended, true).await);
                    let stop = owner.player_typing_next(recipient).await.ok_or(
                        "observer still has the author’s start after disconnect and resume without a stop",
                    )?;
                    assert_eq!(stop.speaker, start.speaker);
                    assert!(!stop.typing);
                    let lost_reply = author.continuity.next_command_id;
                    assert_eq!(resumed.continuity.next_command_id, lost_reply + 1);
                    admitted_wire_fixtures::drive(&owner, &mut resumed, async |peer| {
                        assert!(
                            peer.send(lost_reply, COMMAND_TYPE_PLAYER_TYPING, &encode_intent(true))
                                .await?
                                .is_empty()
                        );
                        assert_eq!(owner.player_typing_next(recipient).await, None);
                        assert!(
                            peer.send(
                                lost_reply + 1,
                                COMMAND_TYPE_PLAYER_TYPING,
                                &encode_intent(true)
                            )
                            .await?
                            .is_empty()
                        );
                        assert_eq!(owner.player_typing_next(recipient).await, Some(start));
                        Ok(())
                    })
                    .await?;
                }
            }
            drop(owner);
            drop(authority);
            drop(seal);
            Ok(())
        }).await?;
        eprintln!("POSTGRES_CASE_COMPLETED {name}");
        Ok(())
    })
}

async fn place_observer(
    dependencies: &Dependencies,
    recipient: AdmittedSession,
    offset: i32,
) -> TestResult {
    let mut runtime = dependencies.runtime.lock().await;
    let position = runtime
        .read_actor_position(dependencies.actor)
        .map_err(debug)?
        .position();
    runtime
        .place_respawned_player(
            recipient.runtime_actor.ok_or("recipient actor")?,
            recipient.game_session_id,
            MovementLocalPosition {
                x: position.x + offset,
                ..position
            },
        )
        .map_err(debug)?;
    Ok(())
}

async fn send(client: &mut DuplexStream, command_id: u64, typing: bool) -> TestResult {
    let frame = encode_client_command(
        1,
        &ClientCommandValue {
            command_id,
            command_type: COMMAND_TYPE_PLAYER_TYPING,
            payload: &encode_intent(typing),
        },
    )
    .map_err(debug)?;
    write_frame(client, &frame).await?;
    Ok(())
}

async fn receive_result(client: &mut DuplexStream, command_id: u64) -> TestResult<CommandStatus> {
    loop {
        let bytes = read_live_frame(client, 1).await?;
        let frame = decode_wire_envelope(&bytes).map_err(debug)?;
        if frame.message_type() == MessageType::CommandResult {
            let result = decode_command_result(frame.payload()).map_err(debug)?;
            assert_eq!(result.command_id, command_id);
            assert!(result.payload.is_empty());
            return Ok(result.status);
        }
    }
}
