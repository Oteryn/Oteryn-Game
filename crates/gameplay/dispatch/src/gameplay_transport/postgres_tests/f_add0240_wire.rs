use super::chat_world_fixture as world;
use super::fixture::{Harness, debug, id, join_two, run};
use super::house_transfer_fixtures::RecoverySource;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::chat::relay::{
    RelayDestination, RelayKey, RelayKeyRing, RelayLine, ReplayWindow, channel_name,
};
use crate::durability::guild_chat_fixture::uuid;
use crate::foundation::{
    AuthenticatedTransportRefV1, CharacterId, CharacterLease, GameSessionId, MessageType,
    decode_wire_envelope,
};
use crate::gameplay_transport::{
    ComposedFreshAdmission,
    capabilities::{BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities},
    chat_relay::ChatRelay,
    connection::{
        AdmittedSession, ConnectionEnd, ConnectionIdentifiers, ControlLossResult,
        FirstEntryOutcome, IDLE_LIVENESS, admit_frame, serve_admitted,
    },
    tcp_tls::{read_frame, write_frame},
};
use oteryn_protocol_oteryn::{
    ClientCommandValue, CommandStatus,
    chat::{self, ChatDisposition, ChatIntent, ChatLine},
    decode_command_result, decode_snapshot_begin, decode_state_delta, encode_client_command,
    recovery::{ClientResumeValue, encode_client_resume},
};
use std::{
    sync::{Arc, atomic::Ordering},
    time::Duration,
};
use tokio::io::{AsyncWriteExt, DuplexStream};

#[test]
fn party_chat_delivers_one_visible_wire_line_to_a_member_on_another_channel() -> TestResult {
    run_case(
        "party_chat_delivers_one_visible_wire_line_to_a_member_on_another_channel",
        Case::Delivery,
    )
}

#[test]
fn party_chat_rejects_malformed_intent() -> TestResult {
    run_case("party_chat_rejects_malformed_intent", Case::Malformed)
}

#[test]
fn party_chat_rejects_unnegotiated_intent() -> TestResult {
    run_case("party_chat_rejects_unnegotiated_intent", Case::Unnegotiated)
}

#[test]
fn party_chat_reports_unavailable_with_no_publish_when_relay_is_missing() -> TestResult {
    run_case(
        "party_chat_reports_unavailable_with_no_publish_when_relay_is_missing",
        Case::MissingRelay,
    )
}

#[test]
fn party_chat_flood_starts_mute_and_remaining_wait_takes_precedence_over_membership() -> TestResult
{
    run_case(
        "party_chat_flood_starts_mute_and_remaining_wait_takes_precedence_over_membership",
        Case::Flood,
    )
}

#[test]
fn party_chat_reports_unavailable_when_postgres_membership_cannot_be_read() -> TestResult {
    run_case(
        "party_chat_reports_unavailable_when_postgres_membership_cannot_be_read",
        Case::UnavailableMembership,
    )
}

#[test]
fn party_chat_recovers_lost_ack_once_and_refuses_the_superseded_sender() -> TestResult {
    run_case(
        "party_chat_recovers_lost_ack_once_and_refuses_the_superseded_sender",
        Case::LostAck,
    )
}

#[derive(Clone, Copy)]
enum Case {
    Delivery,
    Malformed,
    Unnegotiated,
    MissingRelay,
    UnavailableMembership,
    Flood,
    LostAck,
}

fn run_case(name: &'static str, case: Case) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            run(async |admin| {
                let h = Harness::create_with_admission_seed(admin, "f_add0240_wire", true, false)
                    .await?;
                let result =
                    tokio::time::timeout(Duration::from_secs(60), scenario(&h, case)).await;
                h.cleanup().await?;
                result??;
                println!("POSTGRES_CASE_COMPLETED {name}");
                Ok(())
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "party chat wire thread panicked")??;
    Ok(())
}

async fn scenario(h: &Harness, case: Case) -> TestResult {
    prepare_current_session(h).await?;
    let (recipient_node, second) = world::admit_second_node(h).await?;
    let mut transaction = h.pool.begin().await?;
    sqlx::query("INSERT INTO game_parties(party_id,world_id,leader_character_id,revision,next_seq) VALUES($1::uuid,$2::uuid,$3::uuid,1,3)")
        .bind(uuid(id(201))).bind(uuid(id(42))).bind(uuid(id(41))).execute(&mut *transaction).await?;
    for (member, channel, seq) in [
        (41, 43, 1_i32),
        (world::RECIPIENT, world::RECIPIENT_CHANNEL, 2),
    ] {
        sqlx::query("INSERT INTO game_party_members(character_id,party_id,seq,presence_state,presence_channel_id) VALUES($1::uuid,$2::uuid,$3,1,$4::uuid)")
            .bind(uuid(id(member))).bind(uuid(id(201))).bind(seq).bind(uuid(id(channel))).execute(&mut *transaction).await?;
    }
    transaction.commit().await?;

    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut first = Dependencies::new()?;
    let mut fence = super::fixture::fence(1)?.item_fence();
    fence.character_lease_generation = 2;
    first.admitted.item_fence = Some(fence);
    first.admitted.first_entry = FirstEntryOutcome::Positioned;
    {
        let mut runtime = first.runtime.lock().await;
        runtime
            .initialize_first_entry_position(first.actor)
            .map_err(debug)?;
        runtime
            .bind_attacker_lease(
                first.actor,
                first.admitted.game_session_id,
                CharacterLease::new(CharacterId::decode(&id(41)).map_err(debug)?, 2)
                    .map_err(debug)?,
            )
            .map_err(debug)?;
    }
    let coordinator =
        crate::gameplay_transport::spell_premium_coordinator::SpellPremiumCoordinator::new(
            Default::default(),
            None,
            None,
            Some(h.root.clone()),
        );
    let mut sender = first.owner(h, &authority);
    sender.premium_coordinator = Some(&coordinator);
    let recovery = if matches!(case, Case::LostAck) {
        Some(RecoverySource::start(h).await?)
    } else {
        None
    };
    if let Some(recovery) = &recovery {
        sender.evidence = &recovery.evidence;
    }
    let mut recipient = second.owner(h, &authority);
    recipient.holder = &recipient_node;
    recipient.premium_coordinator = Some(&coordinator);
    assert_ne!(sender.channel_id, recipient.channel_id);
    first.initialize(&sender).await;
    second.initialize(&recipient).await;

    let selected =
        SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, &[6, 7, 42, 240])
            .ok_or("party chat capability selection")?;
    let mut send_session = first.admitted;
    send_session.continuity.selected_capabilities = if matches!(case, Case::Unnegotiated) {
        SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, &[6, 7, 42])
            .ok_or("chat without Party room")?
    } else {
        selected
    };
    let mut receive_session = second.admitted;
    receive_session.continuity.selected_capabilities = selected;

    let ring = RelayKeyRing::new(vec![RelayKey::new(1, 0, [24; 32])]).map_err(debug)?;
    let relay = ChatRelay::new(
        ring.clone(),
        id(42),
        h.root
            .chat_relay_connect_options()
            .ok_or("relay endpoint")?,
    )
    .map_err(debug)?;
    relay.force_ready(micros(h).await?);
    if !matches!(case, Case::MissingRelay) {
        sender.states.chat.install_relay(Arc::new(relay));
    }
    sender
        .states
        .test_owner_time
        .store(1_000_000, Ordering::Relaxed);
    let channel = channel_name(&uuid(id(42))).map_err(debug)?;
    let mut audit = sqlx::postgres::PgListener::connect_with(&h.pool).await?;
    audit.listen(&channel).await?;

    let text = "Across the party";
    let payload =
        chat::encode_chat_intent(&ChatIntent::Party { text: text.into() }).map_err(debug)?;
    let expected = match case {
        Case::Malformed | Case::Unnegotiated => None,
        Case::MissingRelay | Case::UnavailableMembership => {
            Some((ChatDisposition::ChatUnavailable, 0))
        }
        Case::Delivery | Case::Flood | Case::LostAck => Some((ChatDisposition::Ok, 0)),
    };
    let publishes = match case {
        Case::Delivery | Case::LostAck => 1,
        Case::Flood => crate::chat::spam::BUCKET_LINES,
        _ => 0,
    };
    if matches!(case, Case::LostAck) {
        lose_ack_and_replay(&sender, send_session, &payload, &mut audit).await?;
        return publication_barrier(h, &channel, &mut audit).await;
    }
    let (mut server, mut client) = tokio::io::duplex(65_536);
    let (end, result) = join_two(
        serve_admitted(&mut server, send_session, &sender, IDLE_LIVENESS),
        async {
            wait_for_snapshot(&mut client).await?;
            let mut command = send_session;
            let input = if matches!(case, Case::Malformed) {
                &[0x72, 0x00][..]
            } else {
                &payload
            };
            if matches!(case, Case::UnavailableMembership) {
                // The harness owns this disposable database. Fail the production custody read
                // while leaving relay LISTEN and command transport available.
                sqlx::query("ALTER TABLE game_party_members RENAME TO unavailable_party_members")
                    .execute(&h.pool)
                    .await?;
            }
            for _ in 0..publishes.max(1) {
                exchange(&mut client, command, input, expected).await?;
                command.continuity.next_command_id += 1;
            }
            if matches!(case, Case::Flood) {
                // Crystal 201189f8 src/game/game.cpp:6726-6750 checks mute before
                // consuming the message buffer or dispatching to the channel.
                // Tibia Wiki: https://tibia.fandom.com/wiki/Muted (first mute is 5 s).
                exchange(
                    &mut client,
                    command,
                    input,
                    Some((ChatDisposition::Muted, 5)),
                )
                .await?;
                command.continuity.next_command_id += 1;
                // Disband the seeded two-member party. Its current leader cannot
                // be removed independently of the party.
                sqlx::query("DELETE FROM game_parties WHERE party_id=$1::uuid")
                    .bind(uuid(id(201)))
                    .execute(&h.pool)
                    .await?;
                sender
                    .states
                    .test_owner_time
                    .store(3_000_000, Ordering::Relaxed);
                exchange(
                    &mut client,
                    command,
                    input,
                    Some((ChatDisposition::Muted, 3)),
                )
                .await?;
                // Crystal 201189f8 src/creatures/interactions/chat.cpp:686-695
                // resolves Party chat through current membership.
                command.continuity.next_command_id += 1;
                sender
                    .states
                    .test_owner_time
                    .store(6_000_000, Ordering::Relaxed);
                exchange(
                    &mut client,
                    command,
                    input,
                    Some((ChatDisposition::NotAllowed, 0)),
                )
                .await?;
            }
            client.shutdown().await?;
            Ok::<_, Box<dyn std::error::Error>>(())
        },
    )
    .await;
    result?;
    assert!(
        matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)),
        "{end:?}"
    );

    let mut receiver = ReplayWindow::starting_at(0);
    let mut relayed = Vec::new();
    for _ in 0..publishes {
        let notification = audit.recv().await?;
        let line = receiver
            .receive(&ring, &channel, notification.payload(), micros(h).await?)
            .map_err(debug)?;
        assert!(
            matches!(line.destination, RelayDestination::Party { party_id } if party_id == id(201))
        );
        relayed.push(line);
    }
    publication_barrier(h, &channel, &mut audit).await?;
    if matches!(case, Case::Delivery) {
        let line = relayed.first().ok_or("missing party publication")?;
        let lines = read_recipient(&recipient, receive_session, line).await?;
        assert_eq!(
            lines,
            vec![ChatLine::Party {
                speaker_name: line.sender_name.as_str().into(),
                text: text.into()
            }]
        );
    }
    Ok(())
}

async fn publication_barrier(
    h: &Harness,
    channel: &str,
    audit: &mut sqlx::postgres::PgListener,
) -> TestResult {
    sqlx::query("SELECT pg_notify($1, 'barrier')")
        .bind(channel)
        .execute(&h.pool)
        .await?;
    assert_eq!(audit.recv().await?.payload(), "barrier");
    Ok(())
}

struct Replacement(AuthenticatedTransportRefV1);

impl ConnectionIdentifiers for Replacement {
    fn game_session_id(&self) -> Option<GameSessionId> {
        None
    }

    fn transport_ref(&self) -> Option<AuthenticatedTransportRefV1> {
        Some(self.0)
    }
}

async fn lose_ack_and_replay(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    original: AdmittedSession,
    payload: &[u8],
    audit: &mut sqlx::postgres::PgListener,
) -> TestResult {
    let (mut server, mut client) = tokio::io::duplex(65_536);
    let (end, sequence) = join_two(
        serve_admitted(&mut server, original, owner, IDLE_LIVENESS),
        async {
            let begin = read_frame(&mut client).await?;
            let begin = decode_wire_envelope(&begin).map_err(debug)?;
            assert_eq!(begin.message_type(), MessageType::SnapshotBegin);
            let sequence = decode_snapshot_begin(begin.payload())
                .map_err(debug)?
                .target_server_sequence;
            wait_for_snapshot(&mut client).await?;
            write_party(&mut client, original, payload).await?;
            // The relay proves that the effect committed before we close the transport.
            assert_ne!(audit.recv().await?.payload(), "barrier");
            drop(client);
            Ok::<_, Box<dyn std::error::Error>>(sequence)
        },
    )
    .await;
    let last_applied_server_sequence = sequence?;
    let ConnectionEnd::AdmittedThenDisconnected(lost) = end else {
        return Err(format!("party send ended with {end:?}").into());
    };
    assert_eq!(
        lost.continuity.next_command_id,
        original.continuity.next_command_id + 1
    );
    owner.root.await_ready().await?;
    assert_eq!(
        owner
            .lose_control_for_cause(lost, Duration::ZERO, None)
            .await,
        ControlLossResult::Recorded
    );

    super::maintain_ready(owner.root).await?;
    let nonce = 81;
    let token = RecoverySource::token(nonce)?;
    let transport = Replacement(AuthenticatedTransportRefV1::decode(&[nonce; 16]).map_err(debug)?);
    let request = encode_client_resume(&ClientResumeValue {
        game_session_id: lost.game_session_id,
        reconnect_material: token.as_bytes(),
        last_applied_server_sequence,
        schema_revision: 1,
        client_build_id: "party-chat-replay",
        supported_capabilities: lost.continuity.selected_capabilities.as_slice(),
    })
    .map_err(debug)?;
    let (mut server, mut client) = tokio::io::duplex(65_536);
    let resumed = admit_frame(&mut server, &request, owner, &transport)
        .await
        .map_err(debug)?;
    assert_eq!(resumed.game_session_id, original.game_session_id);
    assert_eq!(
        resumed.continuity.connection_generation,
        original.continuity.connection_generation + 1
    );
    assert_eq!(
        resumed.continuity.next_command_id,
        lost.continuity.next_command_id
    );
    let (end, driven) = join_two(
        serve_admitted(&mut server, resumed, owner, IDLE_LIVENESS),
        async {
            let accepted = read_frame(&mut client).await?;
            assert_eq!(
                decode_wire_envelope(&accepted)
                    .map_err(debug)?
                    .message_type(),
                MessageType::ServerResumeAccepted
            );
            wait_for_snapshot(&mut client).await?;
            let actor = original.runtime_actor.ok_or("sender actor")?;
            let stale = crate::gameplay_transport::guild_chat::wire::dispatch(
                owner,
                original,
                actor,
                original.continuity.next_command_id,
                payload,
            )
            .await
            .map_err(|()| "stale Party chat was not routed")?
            .ok_or("stale Party chat result")?
            .0;
            assert_eq!(
                (stale.disposition, stale.wait_seconds),
                (ChatDisposition::Rejected, 0)
            );

            let mut replay = resumed;
            replay.continuity.next_command_id = original.continuity.next_command_id;
            write_party(&mut client, replay, payload).await?;
            let (status, result) = read_party_result(&mut client, replay).await?;
            assert_eq!(status, CommandStatus::DuplicateReplay);
            let result = chat::decode_chat_intent_result(&result).map_err(debug)?;
            assert_eq!(
                (result.disposition, result.wait_seconds),
                (ChatDisposition::Ok, 0)
            );
            client.shutdown().await?;
            Ok::<_, Box<dyn std::error::Error>>(())
        },
    )
    .await;
    driven?;
    assert!(
        matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)),
        "{end:?}"
    );
    Ok(())
}

async fn micros(h: &Harness) -> TestResult<u64> {
    let now: i64 =
        sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp())*1000000)::bigint")
            .fetch_one(&h.pool)
            .await?;
    Ok(u64::try_from(now)?)
}

async fn wait_for_snapshot(client: &mut DuplexStream) -> TestResult {
    loop {
        let bytes = read_frame(client).await?;
        if decode_wire_envelope(&bytes).map_err(debug)?.message_type()
            == MessageType::SnapshotCommit
        {
            return Ok(());
        }
    }
}

async fn exchange(
    client: &mut DuplexStream,
    session: AdmittedSession,
    payload: &[u8],
    expected: Option<(ChatDisposition, u32)>,
) -> TestResult {
    write_party(client, session, payload).await?;
    let (status, payload) = read_party_result(client, session).await?;
    if let Some(expected) = expected {
        assert_eq!(status, CommandStatus::Accepted);
        let outcome = chat::decode_chat_intent_result(&payload).map_err(debug)?;
        assert_eq!((outcome.disposition, outcome.wait_seconds), expected);
    } else {
        assert_eq!(status, CommandStatus::Rejected);
        assert!(payload.is_empty());
    }
    Ok(())
}

async fn write_party(
    client: &mut DuplexStream,
    session: AdmittedSession,
    payload: &[u8],
) -> TestResult {
    let frame = encode_client_command(
        session.continuity.connection_generation,
        &ClientCommandValue {
            command_id: session.continuity.next_command_id,
            command_type: chat::COMMAND_TYPE_CHAT_INTENT,
            payload,
        },
    )
    .map_err(debug)?;
    write_frame(client, &frame).await?;
    Ok(())
}

async fn read_party_result(
    client: &mut DuplexStream,
    session: AdmittedSession,
) -> TestResult<(CommandStatus, Vec<u8>)> {
    loop {
        let bytes = read_frame(client).await?;
        let env = decode_wire_envelope(&bytes).map_err(debug)?;
        if env.message_type() != MessageType::CommandResult {
            continue;
        }
        let result = decode_command_result(env.payload()).map_err(debug)?;
        assert_eq!(result.command_id, session.continuity.next_command_id);
        return Ok((result.status, result.payload.to_vec()));
    }
}

async fn read_recipient(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    session: AdmittedSession,
    line: &RelayLine,
) -> TestResult<Vec<ChatLine>> {
    let (mut server, mut client) = tokio::io::duplex(65_536);
    let (end, result) = join_two(
        async {
            let end = serve_admitted(&mut server, session, owner, IDLE_LIVENESS).await;
            let _ = server.shutdown().await;
            end
        },
        async {
            wait_for_snapshot(&mut client).await?;
            owner.states.chat.deliver(line);
            let mut lines = Vec::new();
            loop {
                let bytes = read_frame(&mut client).await?;
                let env = decode_wire_envelope(&bytes).map_err(debug)?;
                if env.message_type() == MessageType::StateDelta {
                    let delta = decode_state_delta(env.payload()).map_err(debug)?;
                    if delta.domain_id == chat::STATE_DOMAIN_CHAT
                        && delta.delta_type == chat::DELTA_TYPE_CHAT_LINE_V1
                    {
                        lines.push(chat::decode_chat_line(delta.payload).map_err(debug)?);
                        break;
                    }
                }
            }
            client.shutdown().await?;
            // Drain frames already written in the same refresh.
            loop {
                let bytes = match read_frame(&mut client).await {
                    Ok(bytes) => bytes,
                    Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => break,
                    Err(error) => return Err(error.into()),
                };
                let env = decode_wire_envelope(&bytes).map_err(debug)?;
                if env.message_type() == MessageType::StateDelta {
                    let delta = decode_state_delta(env.payload()).map_err(debug)?;
                    if delta.domain_id == chat::STATE_DOMAIN_CHAT
                        && delta.delta_type == chat::DELTA_TYPE_CHAT_LINE_V1
                    {
                        lines.push(chat::decode_chat_line(delta.payload).map_err(debug)?);
                    }
                }
            }
            Ok::<_, Box<dyn std::error::Error>>(lines)
        },
    )
    .await;
    assert!(
        matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)),
        "{end:?}"
    );
    result
}
