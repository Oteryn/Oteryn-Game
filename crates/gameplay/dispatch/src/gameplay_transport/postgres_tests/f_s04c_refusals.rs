use crate::bestiary_postgres_harness::{
    self as fixture, CHANNEL, Harness, TestResult, WORLD, debug, id,
};
use crate::chat::relay::{RelayDestination, RelayKey, RelayKeyRing, ReplayWindow, channel_name};
use crate::foundation::{ChannelId, ChannelRuntimeV1, WorldId};
use crate::foundation::{MessageType, decode_wire_envelope};
use crate::gameplay_transport::capabilities::{
    BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
};
use crate::gameplay_transport::chat_relay::ChatRelay;
use crate::gameplay_transport::connection::{
    AdmittedSession, ConnectionEnd, ControlLossResult, ControllerBinding, FirstEntryOutcome,
    FreshAdmissionAuthority, IDLE_LIVENESS, SessionContinuity, serve_admitted,
};
use crate::gameplay_transport::tcp_tls::{read_frame, write_frame};
use oteryn_gameplay_content::content::channel_content_pin::ChannelContentPin;
use oteryn_protocol_oteryn::chat::{
    self, ChatDisposition, ChatIntent, ChatIntentResult, ChatLine, ChatRoom,
};
use oteryn_protocol_oteryn::{
    ClientCommandValue, CommandStatus, decode_command_result, decode_state_delta,
    encode_client_command,
};
use std::{
    sync::{Arc, atomic::Ordering},
    time::Duration,
};
use tokio::sync::Mutex;

#[test]
fn public_chat_refuses_invalid_and_unauthorized_intents_without_publishing() -> TestResult {
    run(
        "public_chat_refuses_invalid_and_unauthorized_intents_without_publishing",
        Case::Refusals,
    )
}

#[test]
fn public_chat_applies_rookgaard_level_and_advertising_waits_on_wire() -> TestResult {
    run(
        "public_chat_applies_rookgaard_level_and_advertising_waits_on_wire",
        Case::Advertising,
    )
}

#[test]
fn public_chat_replays_committed_help_mute_after_lost_ack_without_extending_it() -> TestResult {
    run(
        "public_chat_replays_committed_help_mute_after_lost_ack_without_extending_it",
        Case::LostAcknowledgement,
    )
}

#[test]
fn public_chat_relay_delivers_one_wire_line_to_each_current_member() -> TestResult {
    run(
        "public_chat_relay_delivers_one_wire_line_to_each_current_member",
        Case::Delivery,
    )
}

#[derive(Clone, Copy)]
enum Case {
    Refusals,
    Advertising,
    LostAcknowledgement,
    Delivery,
}

fn run(name: &'static str, case: Case) -> TestResult {
    let Some(admin) = fixture::configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            fixture::runtime().map_err(debug)?.block_on(async move {
                let h = Harness::create_with_admission_seed(
                    admin,
                    "f_s04c_chat",
                    false,
                    !matches!(case, Case::LostAcknowledgement),
                )
                .await
                .map_err(debug)?;
                super::fixture::run_harness_case(
                    h,
                    async |h| scenario(h, case).await,
                    Harness::cleanup,
                )
                .await
                .map_err(|error| error.to_string())
            })
        })?
        .join()
        .map_err(|_| "public chat refusal thread panicked")??;
    eprintln!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}

fn help(text: impl Into<String>) -> Result<Vec<u8>, String> {
    chat::encode_chat_intent(&ChatIntent::Room {
        room: ChatRoom::Help,
        text: text.into(),
    })
    .map_err(debug)
}

async fn scenario(h: &Harness, case: Case) -> TestResult {
    let source =
        super::house_transfer_fixtures::RecoverySource::start_on(&h.root, &h.node, None).await?;
    let mut currents = Vec::new();
    if matches!(case, Case::LostAcknowledgement) {
        super::house_transfer_fixtures::prepare_owned_session_on(&h.root, &h.node, &h.pool).await?;
        use crate::durability::fresh_admission::FreshAdmissionStore;
        use crate::foundation::GameSessionId;
        let (current, _) = FreshAdmissionStore::from_root(h.root.clone())
            .current_session_at(GameSessionId::decode(&id(fixture::SESSION)).map_err(debug)?)
            .await?;
        currents.push(current);
    }
    let players = crate::world_party_runtime_postgres_cases::FreshPlayerOwners {
        root: h.root.clone(),
        node: h.node.clone(),
        recovery: &h.recovery,
    };
    for (index, (character, account, session)) in [(60, 63, 70), (61, 64, 71), (62, 65, 72)]
        .into_iter()
        .enumerate()
    {
        if index == 2 && !matches!(case, Case::Delivery | Case::LostAcknowledgement) {
            break;
        }
        if index == 0 && matches!(case, Case::LostAcknowledgement) {
            continue;
        }
        // Fresh peers reuse the runtime guard published by the moderator fixture.
        // Sample after that publication so its observation cannot be in the future.
        let now: i64 =
            sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
                .fetch_one(&h.pool)
                .await?;
        let (current, _) =
            crate::world_party_runtime_postgres_cases::committed_fresh_player_from_source_owned(
                &players,
                character,
                account,
                session,
                now,
                Some("platform-test"),
            )
            .await?;
        currents.push(current);
    }
    let seal = h.recovery.seal_current().map_err(debug)?;
    let recovery = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = WorldId::decode(&id(WORLD)).map_err(debug)?;
    let channel = ChannelId::decode(&id(CHANNEL)).map_err(debug)?;
    let room = crate::content::qualify_native_entry_room(world).map_err(debug)?;
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        world,
        channel,
        h.node.fact().node_id(),
        h.node.fact().registration_revision(),
        1,
        1,
        "runtime-scope-assignment:1",
        5,
        ChannelContentPin::test(world),
    )
    .map_err(debug)?;
    let mut admitted = Vec::new();
    for current in &currents {
        let session = current.current_game_session_id();
        let reservation = runtime.reserve_fresh_session(session).map_err(debug)?;
        let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .bind_attacker_lease(actor, session, current.current_character_lease())
            .map_err(debug)?;
        runtime
            .initialize_first_entry_position(actor)
            .map_err(debug)?;
        admitted.push(AdmittedSession {
            game_session_id: session,
            world_id: world,
            channel_id: channel,
            runtime_actor: Some(actor),
            first_entry: FirstEntryOutcome::Positioned,
            controller: None,
            continuity: SessionContinuity::FRESH,
            item_fence: crate::gameplay_transport::item_fence_of(*current),
        });
    }
    let content = crate::world_runtime::ReferenceContentGeneration::from_content(room.door())
        .map_err(debug)?;
    let door_fence = crate::world_runtime::ScopeContentGenerationFence::for_test(
        currents[0].current_runtime_scope(),
        currents[0].current_scope_generation(),
        content,
    );
    let door = Mutex::new(
        crate::world_runtime::bind_native_entry_door(
            room.door(),
            &door_fence,
            currents[0].current_runtime_scope(),
            currents[0].current_scope_generation(),
        )
        .map_err(debug)?,
    );
    let spells = crate::spell::cast::v1_spell_book().map_err(debug)?;
    let achievements =
        crate::achievement_catalogue::AchievementCatalogue::embedded().map_err(debug)?;
    let charms =
        crate::content::charm_source::CanonicalCharmCatalogue::embedded().map_err(debug)?;
    let runtime = Mutex::new(runtime);
    use crate::gameplay_transport::composed_test_owner::{ComposedTestOwner, empty_capabilities};
    let make_owner = || -> TestResult<_> {
        Ok(ComposedTestOwner {
            root: &h.root,
            character: &recovery,
            holder: &h.node,
            evidence: &source.evidence,
            world_id: world,
            channel_id: channel,
            required_capabilities: empty_capabilities(world, channel)?,
            runtime: &runtime,
            door: &door,
            spells: &spells,
            achievements: &achievements,
            imported_charms: &charms,
            room: &room,
        }
        .build())
    };
    let owner = make_owner()?;
    if matches!(case, Case::Advertising) {
        owner.states.test_owner_time.store(1, Ordering::Relaxed);
    }
    let mut sessions = admitted.into_iter();
    let mut admitted = sessions.next().ok_or("sender session")?;
    let mut target = sessions.next().ok_or("recipient session")?;
    let target_fence = target.item_fence.ok_or("target fence")?;
    let target_name: String = sqlx::query_scalar(
        "SELECT name FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(target_fence.character_id.as_bytes().as_slice())
    .fetch_one(&h.pool)
    .await?;

    let caps: &[u32] = match case {
        Case::Refusals => &[6, 7, 80],
        Case::Delivery | Case::LostAcknowledgement => &[6, 7],
        Case::Advertising => &[6, 7, 80, 259],
    };
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, caps)
            .ok_or("selected chat capabilities")?;
    assert_eq!(admitted.continuity.selected_capabilities.as_slice(), caps);
    let moderator = admitted.item_fence.ok_or("moderator fence")?;
    if matches!(case, Case::Refusals) {
        for (character, receipt) in [
            (moderator.character_id, 90),
            (target_fence.character_id, 91),
        ] {
            issue_role(h, character, 0, 2, receipt).await?;
        }
    }

    let ring = RelayKeyRing::new(vec![RelayKey::new(1, 0, [1; 32])]).map_err(debug)?;
    let world = *admitted.world_id.as_bytes();
    let relay = Arc::new(
        ChatRelay::new(
            ring.clone(),
            world,
            h.root
                .chat_relay_connect_options()
                .ok_or("relay endpoint")?,
        )
        .map_err(debug)?,
    );
    owner.states.chat.install_relay(Arc::clone(&relay));
    owner
        .chat_admit(
            admitted.runtime_actor.ok_or("moderator actor")?,
            admitted.game_session_id,
        )
        .await;
    if matches!(case, Case::Delivery) {
        let mut outsider = sessions.next().ok_or("outsider session")?;
        target.continuity.selected_capabilities = admitted.continuity.selected_capabilities;
        outsider.continuity.selected_capabilities = admitted.continuity.selected_capabilities;
        let recipient_owner = make_owner()?;
        let recipient_relay = Arc::new(
            ChatRelay::new_for_chat_fixture(
                ring,
                world,
                h.root
                    .chat_relay_connect_options()
                    .ok_or("recipient relay endpoint")?,
            )
            .map_err(debug)?,
        );
        recipient_owner
            .states
            .chat
            .install_relay(Arc::clone(&recipient_relay));
        let sender_name = owner
            .states
            .chat
            .speaker_name(admitted.game_session_id)
            .ok_or("sender name")?;
        let shutdown = oteryn_foundation::CancellationToken::new();
        let negotiations = async {
            while !recipient_relay.is_ready() {
                tokio::task::yield_now().await;
            }
            make_ready(h, &relay).await?;
            delivery(
                &owner,
                &recipient_owner,
                admitted,
                target,
                outsider,
                &sender_name,
            )
            .await
        };
        return tokio::time::timeout(Duration::from_secs(60), async {
            tokio::select! {
                result = negotiations => result,
                () = recipient_relay.run(&recipient_owner.states.chat, &shutdown) => Err("recipient relay ended".into()),
            }
        }).await?;
    }
    let mut listener = sqlx::postgres::PgListener::connect_with(&h.pool).await?;
    let topic = channel_name(&crate::durability::guild_chat_fixture::uuid(world)).map_err(debug)?;
    listener.listen(&topic).await?;

    if matches!(case, Case::LostAcknowledgement) {
        admitted.controller = Some(ControllerBinding {
            transport: currents[0]
                .current_transport()
                .ok_or("moderator transport")?,
            account_id: id(40),
        });
        issue_role(h, moderator.character_id, 0, 2, 90).await?;
        make_ready(h, &relay).await?;
        return lost_ack(
            h,
            &owner,
            admitted,
            (
                &target_name,
                sessions
                    .next()
                    .and_then(|peer| peer.item_fence)
                    .ok_or("fresh Help moderator fence")?,
            ),
            &mut listener,
            &ring,
            &topic,
        )
        .await;
    }
    let (mut server, mut client) = tokio::io::duplex(16_384);
    let serving = async {
        let end = serve_admitted(&mut server, admitted, &owner, IDLE_LIVENESS).await;
        drop(server);
        end
    };
    let driving = async {
        await_snapshot(&mut client).await?;
        let mut next = admitted.continuity.next_command_id;
        match case {
            Case::Refusals => {
                let open_tutor = encode(&ChatIntent::OpenRoom(ChatRoom::Tutor))?;
                let open_help = encode(&ChatIntent::OpenRoom(ChatRoom::Help))?;
                for (offset, (payload, disposition)) in [
                    (vec![], None),
                    (open_tutor, None),
                    (
                        help("!mute Absent Player")?,
                        Some(ChatDisposition::ChatUnavailable),
                    ),
                    (help("closed room")?, Some(ChatDisposition::RoomNotOpen)),
                    (open_help, Some(ChatDisposition::Ok)),
                    (
                        help("!mute Absent Player")?,
                        Some(ChatDisposition::NotOnline),
                    ),
                    (
                        help(format!("!mute {target_name}"))?,
                        Some(ChatDisposition::NotAllowed),
                    ),
                ]
                .into_iter()
                .enumerate()
                {
                    if offset == 3 {
                        make_ready(h, &relay).await?;
                    }
                    command(
                        &mut client,
                        admitted,
                        &mut next,
                        &payload,
                        disposition.map(|d| (d, 0)),
                    )
                    .await?;
                }
                relay_barrier(h, &mut listener, &topic, 0).await?;
                assert_eq!(
                    sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_chat_help_mutes")
                        .fetch_one(&h.pool)
                        .await?,
                    0
                );
            }
            Case::Advertising => {
                make_ready(h, &relay).await?;
                let room = ChatRoom::AdvertisingRookgaard;
                let chat = &owner.states.chat;
                let session = admitted.game_session_id;
                let fixed = owner.owner_now().get() + 1;
                let clock = &owner.states.test_owner_time;
                clock.store(fixed, Ordering::Relaxed);
                let mainland = encode(&ChatIntent::OpenRoom(ChatRoom::Advertising))?;
                let open = encode(&ChatIntent::OpenRoom(room))?;
                let advert = encode(&ChatIntent::Room {
                    room,
                    text: "Buying a shield".into(),
                })?;
                let open_world = encode(&ChatIntent::OpenRoom(ChatRoom::World))?;
                let world = encode(&ChatIntent::Room {
                    room: ChatRoom::World,
                    text: "Hello World".into(),
                })?;

                // Crystal 201189f8 data/chatchannels/scripts/advertising{,-rook}.lua:1-3,12-23.
                // The vocationless character joins Rookgaard only. Speaking starts at level 2.
                chat.admit_level(session, 1);
                command(
                    &mut client,
                    admitted,
                    &mut next,
                    &mainland,
                    Some((ChatDisposition::NotAllowed, 0)),
                )
                .await?;
                command(
                    &mut client,
                    admitted,
                    &mut next,
                    &open,
                    Some((ChatDisposition::Ok, 0)),
                )
                .await?;
                command(
                    &mut client,
                    admitted,
                    &mut next,
                    &advert,
                    Some((ChatDisposition::LevelTooLow, 0)),
                )
                .await?;
                chat.admit_level(session, 2);
                command(
                    &mut client,
                    admitted,
                    &mut next,
                    &advert,
                    Some((ChatDisposition::Ok, 0)),
                )
                .await?;
                clock.store(fixed + 999_999, Ordering::Relaxed);
                command(
                    &mut client,
                    admitted,
                    &mut next,
                    &advert,
                    Some((ChatDisposition::Exhausted, 120)),
                )
                .await?;
                clock.store(fixed + 1_000_000, Ordering::Relaxed);
                command(
                    &mut client,
                    admitted,
                    &mut next,
                    &advert,
                    Some((ChatDisposition::Exhausted, 119)),
                )
                .await?;

                command(
                    &mut client,
                    admitted,
                    &mut next,
                    &open_world,
                    Some((ChatDisposition::Ok, 0)),
                )
                .await?;
                for _ in 0..2 {
                    command(
                        &mut client,
                        admitted,
                        &mut next,
                        &world,
                        Some((ChatDisposition::Ok, 0)),
                    )
                    .await?;
                }
                command(
                    &mut client,
                    admitted,
                    &mut next,
                    &world,
                    Some((ChatDisposition::Muted, 5)),
                )
                .await?;
                command(
                    &mut client,
                    admitted,
                    &mut next,
                    &advert,
                    Some((ChatDisposition::Muted, 5)),
                )
                .await?;
                clock.store(fixed + 119_999_999, Ordering::Relaxed);
                command(
                    &mut client,
                    admitted,
                    &mut next,
                    &advert,
                    Some((ChatDisposition::Exhausted, 1)),
                )
                .await?;
                clock.store(fixed + 120_000_000, Ordering::Relaxed);
                command(
                    &mut client,
                    admitted,
                    &mut next,
                    &advert,
                    Some((ChatDisposition::Ok, 0)),
                )
                .await?;

                // Crystal 201189f8 advertising-rook.lua:12-23 exempts Gamemasters.
                issue_role(h, moderator.character_id, 0, 4, 92).await?;
                chat.admit_level(session, 1);
                command(
                    &mut client,
                    admitted,
                    &mut next,
                    &advert,
                    Some((ChatDisposition::Ok, 0)),
                )
                .await?;
                clock.store(fixed + 130_000_000, Ordering::Relaxed);
                let english = ChatRoom::English;
                command(
                    &mut client,
                    admitted,
                    &mut next,
                    &encode(&ChatIntent::OpenRoom(english))?,
                    Some((ChatDisposition::Ok, 0)),
                )
                .await?;
                let speech = encode(&ChatIntent::Room {
                    room: english,
                    text: "Good morning".into(),
                })?;
                // Crystal 201189f8 data/chatchannels/scripts/english_chat.lua:2-5.
                chat.admit_level(session, 19);
                command(
                    &mut client,
                    admitted,
                    &mut next,
                    &speech,
                    Some((ChatDisposition::LevelTooLow, 0)),
                )
                .await?;
                chat.admit_level(session, 20);
                command(
                    &mut client,
                    admitted,
                    &mut next,
                    &speech,
                    Some((ChatDisposition::Ok, 0)),
                )
                .await?;

                // Crystal 201189f8 world_chat.lua:2-6 and advertising.lua:1-3,12-23.
                chat.admit_level(session, 1);
                command(
                    &mut client,
                    admitted,
                    &mut next,
                    &world,
                    Some((ChatDisposition::Ok, 0)),
                )
                .await?;
                command(
                    &mut client,
                    admitted,
                    &mut next,
                    &mainland,
                    Some((ChatDisposition::Ok, 0)),
                )
                .await?;
                let mainland_speech = encode(&ChatIntent::Room {
                    room: ChatRoom::Advertising,
                    text: "Buying a shield on the mainland".into(),
                })?;
                command(
                    &mut client,
                    admitted,
                    &mut next,
                    &mainland_speech,
                    Some((ChatDisposition::Ok, 0)),
                )
                .await?;
                relay_barrier(h, &mut listener, &topic, 8).await?;
            }
            Case::LostAcknowledgement | Case::Delivery => {
                return Err("unexpected wire scenario".into());
            }
        }
        drop(client);
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (_, result) = tokio::time::timeout(
        Duration::from_secs(30),
        super::fixture::join_two(serving, driving),
    )
    .await?;
    result
}

async fn issue_role(
    h: &Harness,
    character: crate::domain::CharacterId,
    expected: i64,
    group: i16,
    receipt: u8,
) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL ROLE oteryn_game_control")
        .execute(&mut *tx)
        .await?;
    let revision: i64 = sqlx::query_scalar(
        "SELECT game_chat_role_issue(encode($1,'hex')::uuid,$2,$3,$3,$4,encode($5,'hex')::uuid,'f-s04c')",
    )
    .bind(character.as_bytes().as_slice())
    .bind(expected)
    .bind(group)
    .bind(group >= 4)
    .bind(id(receipt).as_slice())
    .fetch_one(&mut *tx)
    .await?;
    assert_eq!(revision, expected + 1);
    tx.commit().await?;
    Ok(())
}

fn encode(intent: &ChatIntent) -> Result<Vec<u8>, String> {
    chat::encode_chat_intent(intent).map_err(debug)
}

async fn make_ready(h: &Harness, relay: &ChatRelay) -> TestResult {
    let micros: i64 =
        sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp())*1000000)::bigint")
            .fetch_one(&h.pool)
            .await?;
    relay.force_ready(u64::try_from(micros)?);
    Ok(())
}

async fn await_snapshot(client: &mut tokio::io::DuplexStream) -> TestResult {
    loop {
        let frame = read_frame(client).await?;
        if decode_wire_envelope(&frame).map_err(debug)?.message_type()
            == MessageType::SnapshotCommit
        {
            return Ok(());
        }
    }
}

async fn command(
    client: &mut tokio::io::DuplexStream,
    admitted: AdmittedSession,
    next: &mut u64,
    payload: &[u8],
    expected: Option<(ChatDisposition, u32)>,
) -> TestResult {
    let command_id = *next;
    *next += 1;
    send(client, admitted, command_id, payload).await?;
    loop {
        let frame = read_frame(client).await?;
        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
        if envelope.message_type() != MessageType::CommandResult {
            continue;
        }
        let reply = decode_command_result(envelope.payload()).map_err(debug)?;
        assert_eq!(reply.command_id, command_id);
        if let Some((disposition, wait_seconds)) = expected {
            assert_eq!(reply.status, CommandStatus::Accepted);
            assert_eq!(
                chat::decode_chat_intent_result(reply.payload).map_err(debug)?,
                ChatIntentResult {
                    disposition,
                    wait_seconds
                },
                "chat command {command_id}: {:?}",
                chat::decode_chat_intent(payload)
            );
        } else {
            assert_eq!(reply.status, CommandStatus::Rejected);
            assert!(reply.payload.is_empty());
        }
        return Ok(());
    }
}

async fn relay_barrier(
    h: &Harness,
    listener: &mut sqlx::postgres::PgListener,
    topic: &str,
    expected: usize,
) -> TestResult {
    // Each wire result follows its relay send. A notification on the same topic fences all sends.
    sqlx::query("SELECT pg_notify($1, 'f-s04c-barrier')")
        .bind(topic)
        .execute(&h.pool)
        .await?;
    let mut count = 0;
    while listener.recv().await?.payload() != "f-s04c-barrier" {
        count += 1;
    }
    assert_eq!(count, expected, "public chat relay publications");
    Ok(())
}

async fn send(
    client: &mut tokio::io::DuplexStream,
    admitted: AdmittedSession,
    command_id: u64,
    payload: &[u8],
) -> TestResult {
    let frame = encode_client_command(
        admitted.continuity.connection_generation,
        &ClientCommandValue {
            command_id,
            command_type: chat::COMMAND_TYPE_CHAT_INTENT,
            payload,
        },
    )
    .map_err(debug)?;
    write_frame(client, &frame).await?;
    Ok(())
}

async fn lost_ack(
    h: &Harness,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    target: (
        &str,
        crate::durability::item_transfer::CurrentCharacterItemFence,
    ),
    listener: &mut sqlx::postgres::PgListener,
    ring: &RelayKeyRing,
    topic: &str,
) -> TestResult {
    let (target, peer_fence) = target;
    let moderator = admitted.item_fence.ok_or("moderator fence")?.character_id;
    let name: String = sqlx::query_scalar(
        "SELECT name FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(moderator.as_bytes().as_slice())
    .fetch_one(&h.pool)
    .await?;
    let payload = help(format!("!mute {target}"))?;
    let command_id = admitted.continuity.next_command_id + 1;
    let (mut server, mut client) = tokio::io::duplex(64 * 1024);
    let serving = async {
        let end = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await;
        drop(server);
        end
    };
    let committed = async {
        await_snapshot(&mut client).await?;
        let mut next = admitted.continuity.next_command_id;
        command(
            &mut client,
            admitted,
            &mut next,
            &encode(&ChatIntent::OpenRoom(ChatRoom::Help))?,
            Some((ChatDisposition::Ok, 0)),
        )
        .await?;
        assert_eq!(next, command_id);
        send(&mut client, admitted, command_id, &payload).await?;
        // Observation of the real moderation broadcast proves the Help transaction committed.
        let notification = listener.recv().await?;
        drop(client);
        let now: i64 = sqlx::query_scalar(
            "SELECT floor(extract(epoch FROM clock_timestamp())*1000000)::bigint",
        )
        .fetch_one(&h.pool)
        .await?;
        let announcement = ReplayWindow::starting_at(0)
            .receive(ring, topic, notification.payload(), u64::try_from(now)?)
            .map_err(debug)?;
        // Crystal 201189f8 data/chatchannels/scripts/help.lua:20-30.
        assert_eq!(
            announcement.destination,
            RelayDestination::Room {
                room: ChatRoom::Help
            }
        );
        assert_eq!(announcement.sender_name.as_str(), name);
        assert_eq!(
            announcement.text.as_str(),
            format!("{target} has been muted by {name} for using Help Channel inappropriately.")
        );
        deadlines(h, target).await
    };
    let (end, before) = tokio::time::timeout(
        Duration::from_secs(30),
        super::fixture::join_two(serving, committed),
    )
    .await?;
    let before = before?;
    // Crystal 201189f8 help.lua:3-5,28 specifies a 1h condition and 180s speech exhaustion.
    assert_eq!(before.0 - before.1, 3_420_000);
    let ConnectionEnd::AdmittedThenDisconnected(lost) = end else {
        return Err(format!("unexpected end after the committed mute: {end:?}").into());
    };
    assert_eq!(lost.continuity.next_command_id, command_id + 1);
    assert_eq!(
        owner
            .lose_control_for_cause(lost, Duration::ZERO, None)
            .await,
        ControlLossResult::Recorded
    );
    issue_role(h, moderator, 1, 1, 93).await?;
    let token = super::house_transfer_fixtures::RecoverySource::token(98)?;
    let resumed = super::house_transfer_fixtures::resume_same_session(
        owner,
        lost.game_session_id,
        &token,
        98,
        lost.continuity.selected_capabilities.as_slice(),
    )
    .await?;
    assert_eq!(
        resumed.continuity.connection_generation,
        lost.continuity.connection_generation + 1
    );
    assert_eq!(
        resumed.continuity.selected_capabilities,
        lost.continuity.selected_capabilities
    );

    let (mut server, mut client) = tokio::io::duplex(64 * 1024);
    let serving = async {
        let end = serve_admitted(&mut server, resumed, owner, IDLE_LIVENESS).await;
        drop(server);
        end
    };
    let replaying = async {
        await_snapshot(&mut client).await?;
        send(&mut client, resumed, command_id, &payload).await?;
        loop {
            let frame = read_frame(&mut client).await?;
            let envelope = decode_wire_envelope(&frame).map_err(debug)?;
            if envelope.message_type() == MessageType::CommandResult {
                let reply = decode_command_result(envelope.payload()).map_err(debug)?;
                assert_eq!(reply.command_id, command_id);
                assert_eq!(reply.status, CommandStatus::DuplicateReplay);
                assert_eq!(
                    chat::decode_chat_intent_result(reply.payload).map_err(debug)?,
                    ChatIntentResult {
                        disposition: ChatDisposition::Ok,
                        wait_seconds: 0
                    }
                );
                break;
            }
        }
        assert_eq!(deadlines(h, target).await?, before);
        relay_barrier(h, listener, topic, 0).await?;
        assert_eq!(
            sqlx::query_scalar::<_, i64>(
                "SELECT count(*) FROM game_chat_help_receipts
                 WHERE game_session_id=encode($1,'hex')::uuid AND command_id=$2",
            )
            .bind(resumed.game_session_id.as_bytes().as_slice())
            .bind(i64::try_from(command_id)?)
            .fetch_one(&h.pool)
            .await?,
            1
        );

        assert!(
            owner
                .states
                .chat
                .show_rooms(resumed.game_session_id)
                .contains(ChatRoom::Help)
        );
        let next = resumed.continuity.next_command_id;
        let stale_close = encode(&ChatIntent::CloseRoom(ChatRoom::Help))?;
        let closed = crate::gameplay_transport::guild_chat::wire::dispatch(
            owner,
            lost,
            lost.runtime_actor.ok_or("old actor")?,
            next,
            &stale_close,
        )
        .await
        .map_err(|()| "old room close returned malformed wire")?;
        assert_eq!(
            closed.map(|(result, _)| result),
            Some(ChatIntentResult {
                disposition: ChatDisposition::ChatUnavailable,
                wait_seconds: 0,
            })
        );
        let sender =
            crate::domain::character_name::CharacterName::parse("Another Player").map_err(debug)?;
        let text = crate::chat::ChatText::parse("The room belongs to the resumed session")
            .map_err(debug)?;
        owner
            .states
            .chat
            .relay()
            .ok_or("relay")?
            .send(
                RelayDestination::Room {
                    room: ChatRoom::Help,
                },
                sender,
                text,
            )
            .await
            .map_err(debug)?;
        let notice = listener.recv().await?;
        let now: i64 = sqlx::query_scalar(
            "SELECT floor(extract(epoch FROM clock_timestamp())*1000000)::bigint",
        )
        .fetch_one(&h.pool)
        .await?;
        let line = ReplayWindow::starting_at(0)
            .receive(ring, topic, notice.payload(), u64::try_from(now)?)
            .map_err(debug)?;
        owner.states.chat.deliver(&line);

        let current_line = ChatLine::Room {
            room: ChatRoom::Help,
            speaker_name: "Another Player".into(),
            text: "The room belongs to the resumed session".into(),
        };
        assert_eq!(
            owner
                .states
                .chat
                .peek_line(resumed.game_session_id)
                .as_ref(),
            Some(&current_line)
        );
        assert_eq!(owner.guild_chat_next(lost, &mut 1).await, None);
        assert_eq!(read_room_line(&mut client).await?, current_line);
        drop(client);
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (_, result) = tokio::time::timeout(
        Duration::from_secs(30),
        super::fixture::join_two(serving, replaying),
    )
    .await?;
    result?;

    // A fresh moderator addresses the replacement session with its retained loss epoch.
    use crate::durability::chat_public::HelpAction;
    issue_role(h, peer_fence.character_id, 0, 2, 94).await?;
    for (command, action) in [(94, HelpAction::Mute), (95, HelpAction::Unmute)] {
        let outcome = h
            .root
            .mutate_help_channel(
                owner.character,
                owner.holder,
                peer_fence,
                command,
                action,
                crate::domain::character_name::CharacterName::parse(&name).map_err(debug)?,
            )
            .await?
            .ok_or("resumed Help target outcome")?;
        assert_eq!(outcome.result.disposition, ChatDisposition::Ok);
        assert!(outcome.applied);
    }
    Ok(())
}

async fn deadlines(h: &Harness, target: &str) -> TestResult<(i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT condition_until_ms, speech_until_ms FROM game_chat_help_mutes
         JOIN game_character_roots USING (character_id) WHERE name=$1",
    )
    .bind(target)
    .fetch_one(&h.pool)
    .await?)
}

async fn read_room_line(client: &mut tokio::io::DuplexStream) -> TestResult<ChatLine> {
    loop {
        let frame = read_frame(client).await?;
        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
        if envelope.message_type() != MessageType::StateDelta {
            continue;
        }
        let delta = decode_state_delta(envelope.payload()).map_err(debug)?;
        if delta.domain_id == chat::STATE_DOMAIN_CHAT
            && delta.delta_type == chat::DELTA_TYPE_CHAT_LINE_V1
        {
            return Ok(chat::decode_chat_line(delta.payload).map_err(debug)?);
        }
    }
}

async fn delivery(
    source: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    receiver: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    sender: AdmittedSession,
    member: AdmittedSession,
    former_member: AdmittedSession,
    name: &str,
) -> TestResult {
    let (mut send_server, mut send_client) = tokio::io::duplex(64 * 1024);
    let (mut member_server, mut member_client) = tokio::io::duplex(64 * 1024);
    let (mut former_server, mut former_client) = tokio::io::duplex(64 * 1024);
    let mut sending = std::pin::pin!(serve_admitted(
        &mut send_server,
        sender,
        source,
        IDLE_LIVENESS
    ));
    let mut receiving = std::pin::pin!(serve_admitted(
        &mut member_server,
        member,
        receiver,
        IDLE_LIVENESS
    ));
    let mut excluded = std::pin::pin!(serve_admitted(
        &mut former_server,
        former_member,
        receiver,
        IDLE_LIVENESS
    ));

    // The peers use separate relay owners but share one durable fixture holder. Keep all three
    // transports open and poll one server at a time so background reads do not contend for it.
    let mut next = exchange_on(
        sending.as_mut(),
        join_rooms(&mut send_client, sender, false),
    )
    .await?;
    exchange_on(
        receiving.as_mut(),
        join_rooms(&mut member_client, member, false),
    )
    .await?;
    exchange_on(
        excluded.as_mut(),
        join_rooms(&mut former_client, former_member, true),
    )
    .await?;

    source.states.chat.admit_level(sender.game_session_id, 2);
    let expected = ChatLine::Room {
        room: ChatRoom::Help,
        speaker_name: name.into(),
        text: "Where is the depot?".into(),
    };
    let barrier = ChatLine::Room {
        room: ChatRoom::World,
        speaker_name: name.into(),
        text: "World relay checkpoint".into(),
    };
    exchange_on(sending.as_mut(), async {
        command(
            &mut send_client,
            sender,
            &mut next,
            &help("Where is the depot?")?,
            Some((ChatDisposition::Ok, 0)),
        )
        .await?;
        command(
            &mut send_client,
            sender,
            &mut next,
            &encode(&ChatIntent::Room {
                room: ChatRoom::World,
                text: "World relay checkpoint".into(),
            })?,
            Some((ChatDisposition::Ok, 0)),
        )
        .await
    })
    .await?;

    // The World line follows Help on the ordered PostgreSQL relay and marks the boundary
    // on both recipient sockets for the absence and duplicate assertions.
    exchange_on(receiving.as_mut(), async {
        assert_eq!(read_room_line(&mut member_client).await?, expected);
        assert_eq!(read_room_line(&mut member_client).await?, barrier);
        Ok(())
    })
    .await?;
    exchange_on(excluded.as_mut(), async {
        assert_eq!(read_room_line(&mut former_client).await?, barrier);
        Ok(())
    })
    .await
}

async fn exchange_on<T>(
    serving: std::pin::Pin<&mut impl std::future::Future<Output = ConnectionEnd>>,
    driving: impl std::future::Future<Output = TestResult<T>>,
) -> TestResult<T> {
    tokio::select! {
        result = driving => result,
        end = serving => Err(format!("public chat transport ended before delivery: {end:?}").into()),
    }
}

async fn join_rooms(
    client: &mut tokio::io::DuplexStream,
    session: AdmittedSession,
    leave_help: bool,
) -> TestResult<u64> {
    await_snapshot(client).await?;
    let mut next = session.continuity.next_command_id;
    for room in [ChatRoom::Help, ChatRoom::World] {
        command(
            client,
            session,
            &mut next,
            &encode(&ChatIntent::OpenRoom(room))?,
            Some((ChatDisposition::Ok, 0)),
        )
        .await?;
    }
    if leave_help {
        command(
            client,
            session,
            &mut next,
            &encode(&ChatIntent::CloseRoom(ChatRoom::Help))?,
            Some((ChatDisposition::Ok, 0)),
        )
        .await?;
    }
    Ok(next)
}
