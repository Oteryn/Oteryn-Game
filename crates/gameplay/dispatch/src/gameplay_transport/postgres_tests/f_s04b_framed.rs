use super::chat_world_fixture as world;
use super::fixture::{Harness, debug, id, join_two, run};
use super::{Dependencies, TestResult, prepare_current_session, reset};
use crate::chat::relay::{RelayKey, RelayKeyRing};
use crate::foundation::{CharacterId, CharacterLease, MessageType, decode_wire_envelope};
use crate::gameplay_transport::{
    capabilities::{BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities},
    chat_relay::ChatRelay,
    connection::{AdmittedSession, FirstEntryOutcome, IDLE_LIVENESS, serve_admitted},
    spell_premium_coordinator::{SpellPremiumCoordinator, purchase_fixture},
    tcp_tls::{read_frame, write_frame},
};
use oteryn_foundation::CancellationToken;
use oteryn_protocol_oteryn::{
    ClientCommandValue, CommandStatus,
    chat::{
        self, ChatDisposition, ChatIntent, ChatIntentResult, ChatLine,
        private_channel::{
            self, ChatChannelList, InvitedChannel, PrivateChannelIntent as Room, PrivateChannelLine,
        },
    },
    decode_command_result, decode_state_delta, encode_client_command,
};
use std::{collections::VecDeque, future::Future, sync::Arc, time::Duration};
use tokio::io::{AsyncWriteExt, DuplexStream};

#[test]
fn framed_private_room_lifecycle_and_tell_reach_their_cross_node_recipients() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            run(async |admin| {
                reset();
                let h = Harness::create_with_admission_seed(admin, "s04b_framed", true, false).await?;
                h.run_case(async |h| {
                    prepare_current_session(h).await?;
                    {
                        let (node, mut recipient) = world::admit_second_node(h).await?;
                        let seal = h.recovery.seal_current().map_err(debug)?;
                        let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
                        let mut sender = Dependencies::new()?;
                        let mut fence = super::fixture::fence(1)?.item_fence();
                        fence.character_lease_generation = 2;
                        sender.admitted.item_fence = Some(fence);
                        {
                            let mut runtime = sender.runtime.lock().await;
                            runtime.initialize_first_entry_position(sender.actor).map_err(debug)?;
                            runtime.bind_attacker_lease(
                                sender.actor,
                                sender.admitted.game_session_id,
                                CharacterLease::new(CharacterId::decode(&id(41)).map_err(debug)?, 2).map_err(debug)?,
                            ).map_err(debug)?;
                        }
                        sender.admitted.first_entry = FirstEntryOutcome::Positioned;
                        let selected = SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, &[6, 7, 42, 80])
                            .ok_or("private chat capabilities")?;
                        sender.admitted.continuity.selected_capabilities = selected;
                        recipient.admitted.continuity.selected_capabilities = selected;

                        let (consumer, clock, _, _) = purchase_fixture::current(id(40));
                        let premium = SpellPremiumCoordinator::new(consumer, Some(clock), None, Some(h.root.clone()));
                        let mut owner = sender.owner(h, &authority);
                        owner.premium_coordinator = Some(&premium);
                        let target_root = h.independent_root()?;
                        assert!(target_root.maintain_ready_once().await?);
                        let target_authority = target_root.open_character_authority(&seal).await.map_err(debug)?;
                        let mut target = recipient.owner(h, &target_authority);
                        target.root = &target_root;
                        target.holder = &node;
                        assert_eq!(owner.world_id, target.world_id);
                        assert_ne!(owner.channel_id, target.channel_id);
                        assert_ne!(owner.holder.fact().node_id(), target.holder.fact().node_id());
                        sender.initialize(&owner).await;
                        recipient.initialize(&target).await;

                        let keys = RelayKeyRing::new(vec![RelayKey::new(1, 0, [19; 32])]).map_err(debug)?;
                        let options = h.root.chat_relay_connect_options().ok_or("relay endpoint")?;
                        let left = Arc::new(ChatRelay::new_for_chat_fixture(keys.clone(), id(42), options.clone()).map_err(debug)?);
                        let right = Arc::new(ChatRelay::new_for_chat_fixture(keys, id(42), options).map_err(debug)?);
                        owner.states.chat.install_relay(left.clone());
                        target.states.chat.install_relay(right.clone());
                        let stop = CancellationToken::new();
                        let mut listeners = std::pin::pin!(join_two(
                            left.run(&owner.states.chat, &stop),
                            right.run(&target.states.chat, &stop),
                        ));
                        let mut scenario = std::pin::pin!(async {
                            while !left.is_ready() || !right.is_ready() {
                                tokio::task::yield_now().await;
                            }
                            let (mut owner_io, mut sender_wire) = Wire::new(sender.admitted);
                            let (mut target_io, mut recipient_wire) = Wire::new(recipient.admitted);
                            let owner_serve = async {
                                let _ = serve_admitted(&mut owner_io, sender.admitted, &owner, IDLE_LIVENESS).await;
                                owner_io.shutdown().await
                            };
                            let target_serve = async {
                                let _ = serve_admitted(&mut target_io, recipient.admitted, &target, IDLE_LIVENESS).await;
                                target_io.shutdown().await
                            };
                            let drive = async {
                                sender_wire.snapshot().await?;
                                recipient_wire.snapshot().await?;
                                let owner_name: String = sqlx::query_scalar(
                                    "SELECT name FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid",
                                )
                                .bind(id(41).as_slice())
                                .fetch_one(&h.pool)
                                .await?;
                                // Crystal 201189f8 src/game/game.cpp:3848-3859 gates creation on Premium.
                                recipient_wire.room(Room::Create, ChatDisposition::NotAllowed).await?;
                                sender_wire.room(Room::Create, ChatDisposition::Ok).await?;
                                let channel = sender_wire.list_where(|list| list.own_channel.is_some()).await?
                                    .own_channel.ok_or("owner's channel")?;
                                // Crystal 201189f8 src/creatures/interactions/chat.cpp:458-472 allocates the first free slot.
                                assert_eq!(channel, 100);
                                sender_wire.room(Room::Invite { name: world::RECIPIENT_NAME.into() }, ChatDisposition::Ok).await?;
                                let invite = recipient_wire.list_where(|list| !list.invited.is_empty()).await?;
                                assert_eq!(invite.own_channel, None);
                                assert_eq!(invite.invited, [InvitedChannel { channel_id: channel, owner_name: owner_name.clone() }]);
                                recipient_wire.room(Room::Say { channel_id: channel, text: "before joining".into() }, ChatDisposition::RoomNotOpen).await?;
                                recipient_wire.room(Room::Join { channel_id: channel }, ChatDisposition::Ok).await?;
                                sender_wire.room(Room::Say { channel_id: channel, text: "in the room".into() }, ChatDisposition::Ok).await?;
                                let room_line = ChatLine::PrivateChannel(PrivateChannelLine {
                                    channel_id: channel, speaker_name: owner_name.clone(), text: "in the room".into(),
                                });
                                assert_eq!(sender_wire.line().await?, room_line);
                                assert_eq!(recipient_wire.line().await?, room_line);

                                // Crystal 201189f8 src/game/game.cpp:6861-6884 sends the private line to the named player.
                                sender_wire.command(ChatIntent::Private {
                                    recipient_name: world::RECIPIENT_NAME.into(), text: "only for you".into(),
                                }, ChatDisposition::Ok).await?;
                                assert_eq!(recipient_wire.line().await?, ChatLine::Private {
                                    speaker_name: owner_name.clone(), text: "only for you".into(),
                                });
                                recipient_wire.command(ChatIntent::Private {
                                    recipient_name: owner_name, text: "only for the owner".into(),
                                }, ChatDisposition::Ok).await?;
                                assert_eq!(sender_wire.line().await?, ChatLine::Private {
                                    speaker_name: world::RECIPIENT_NAME.into(), text: "only for the owner".into(),
                                });

                                sender_wire.room(Room::Exclude { name: world::RECIPIENT_NAME.into() }, ChatDisposition::Ok).await?;
                                recipient_wire.list_where(|list| list.invited.is_empty()).await?;
                                replay_recipient_chat_frames(&recipient_wire.chat_frames)?;
                                recipient_wire.room(Room::Join { channel_id: channel }, ChatDisposition::NotInvited).await?;
                                sender_wire.room(Room::Invite { name: world::RECIPIENT_NAME.into() }, ChatDisposition::Ok).await?;
                                recipient_wire.list_where(|list| !list.invited.is_empty()).await?;
                                // Crystal 201189f8 src/creatures/interactions/chat.cpp:537-545 deletes the owner's room.

                                sender_wire.room(Room::Leave { channel_id: channel }, ChatDisposition::Ok).await?;
                                sender_wire.list_where(|list| list.own_channel.is_none()).await?;
                                recipient_wire.list_where(|list| list.invited.is_empty()).await?;
                                for (query, expected) in [
                                    ("SELECT count(*) FROM game_private_chat_channels", 0_i64),
                                    ("SELECT count(*) FROM game_private_chat_members", 0),
                                    ("SELECT count(*) FROM game_private_chat_receipts", 10),
                                ] {
                                    let rows: i64 = sqlx::query_scalar(query)
                                        .fetch_one(&h.pool).await?;
                                    assert_eq!(rows, expected, "{query}");
                                }
                                Ok::<(), Box<dyn std::error::Error>>(())
                            };
                            // Dropping the driving future also cancels both serving futures on any assertion failure.
                            let mut serving = std::pin::pin!(join_two(owner_serve, target_serve));
                            let mut drive = std::pin::pin!(drive);
                            std::future::poll_fn(|cx| {
                                let _ = serving.as_mut().poll(cx);
                                drive.as_mut().poll(cx)
                            }).await
                        });
                        tokio::time::timeout(Duration::from_secs(90), std::future::poll_fn(|cx| {
                            let _ = listeners.as_mut().poll(cx);
                            scenario.as_mut().poll(cx)
                        })).await??;
                    }
                    Ok(())
                }).await?;
                eprintln!("POSTGRES_CASE_COMPLETED framed_private_room_lifecycle_and_tell_reach_their_cross_node_recipients");
                Ok(())
            }).map_err(|error| error.to_string())
        })?
        .join().map_err(|_| "framed private chat scenario panicked")?
        .map_err(Into::into)
}

struct Wire {
    stream: DuplexStream,
    admitted: AdmittedSession,
    next_id: u64,
    lines: VecDeque<ChatLine>,
    lists: VecDeque<ChatChannelList>,
    chat_frames: Vec<Vec<u8>>,
}

impl Wire {
    fn new(admitted: AdmittedSession) -> (DuplexStream, Self) {
        let (server, stream) = tokio::io::duplex(1 << 20);
        (
            server,
            Self {
                stream,
                admitted,
                next_id: admitted.continuity.next_command_id,
                lines: VecDeque::new(),
                lists: VecDeque::new(),
                chat_frames: Vec::new(),
            },
        )
    }

    async fn snapshot(&mut self) -> TestResult {
        loop {
            let frame = read_frame(&mut self.stream).await?;
            if decode_wire_envelope(&frame).map_err(debug)?.message_type()
                == MessageType::SnapshotCommit
            {
                return Ok(());
            }
        }
    }

    async fn room(&mut self, intent: Room, expected: ChatDisposition) -> TestResult {
        self.command(ChatIntent::PrivateChannel(intent), expected)
            .await
    }

    async fn command(&mut self, intent: ChatIntent, expected: ChatDisposition) -> TestResult {
        let command_id = self.next_id;
        self.next_id += 1;
        self.send(command_id, &intent).await?;
        let (status, reply) = self.reply(command_id).await?;
        assert_eq!(status, CommandStatus::Accepted, "{intent:?}");
        assert_eq!(reply.disposition, expected, "{intent:?}");
        Ok(())
    }

    async fn send(&mut self, command_id: u64, intent: &ChatIntent) -> TestResult {
        let payload = chat::encode_chat_intent(intent).map_err(debug)?;
        let frame = encode_client_command(
            self.admitted.continuity.connection_generation,
            &ClientCommandValue {
                command_id,
                command_type: chat::COMMAND_TYPE_CHAT_INTENT,
                payload: &payload,
            },
        )
        .map_err(debug)?;
        write_frame(&mut self.stream, &frame).await?;
        Ok(())
    }

    async fn reply(
        &mut self,
        command_id: u64,
    ) -> TestResult<(CommandStatus, chat::ChatIntentResult)> {
        loop {
            let frame = self.read().await?;
            let envelope = decode_wire_envelope(&frame).map_err(debug)?;
            if envelope.message_type() == MessageType::CommandResult {
                let result = decode_command_result(envelope.payload()).map_err(debug)?;
                assert_eq!(result.command_id, command_id);
                return Ok((
                    result.status,
                    chat::decode_chat_intent_result(result.payload).map_err(debug)?,
                ));
            }
        }
    }

    async fn read(&mut self) -> TestResult<Vec<u8>> {
        let frame = read_frame(&mut self.stream).await?;
        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
        if envelope.message_type() == MessageType::StateDelta {
            let delta = decode_state_delta(envelope.payload()).map_err(debug)?;
            if delta.domain_id == chat::STATE_DOMAIN_CHAT {
                self.chat_frames.push(frame.clone());
                match delta.delta_type {
                    chat::DELTA_TYPE_CHAT_LINE_V1 => self
                        .lines
                        .push_back(chat::decode_chat_line(delta.payload).map_err(debug)?),
                    private_channel::DELTA_TYPE_CHAT_CHANNEL_LIST_V1 => self.lists.push_back(
                        private_channel::decode_channel_list(delta.payload).map_err(debug)?,
                    ),
                    _ => {}
                }
            }
        }
        Ok(frame)
    }

    async fn line(&mut self) -> TestResult<ChatLine> {
        loop {
            if let Some(line) = self.lines.pop_front() {
                return Ok(line);
            }
            self.read().await?;
        }
    }

    async fn list_where(
        &mut self,
        matches: impl Fn(&ChatChannelList) -> bool,
    ) -> TestResult<ChatChannelList> {
        loop {
            while let Some(list) = self.lists.pop_front() {
                if matches(&list) {
                    return Ok(list);
                }
            }
            self.read().await?;
        }
    }
}

#[test]
fn lost_create_invite_and_tell_acknowledgements_replay_once_after_reconnect() -> TestResult {
    reconnect_private_chat(
        "lost_create_invite_and_tell_acknowledgements_replay_once_after_reconnect",
        ReconnectCase::Room,
    )
}

#[test]
fn superseded_connection_cannot_take_the_reconnected_recipients_tell() -> TestResult {
    reconnect_private_chat(
        "superseded_connection_cannot_take_the_reconnected_recipients_tell",
        ReconnectCase::GhostFromUnconfiguredNode,
    )
}

#[test]
fn resumed_ghost_is_not_online_at_the_tell_recipient_limit() -> TestResult {
    reconnect_private_chat(
        "resumed_ghost_is_not_online_at_the_tell_recipient_limit",
        ReconnectCase::GhostAtRecipientLimit,
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ReconnectCase {
    Room,
    GhostFromUnconfiguredNode,
    GhostAtRecipientLimit,
}

fn reconnect_private_chat(case_name: &'static str, case: ReconnectCase) -> TestResult {
    use super::house_transfer_fixtures::{RecoverySource, prepare_owned_session};
    use crate::gameplay_transport::connection::FreshAdmissionAuthority;

    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            run(async |admin| {
                reset();
                let h = Harness::create_with_admission_seed(admin, "s04b_recovery", true, false)
                    .await?;
                h.run_case(async |h| {
                    prepare_owned_session(h).await?;
                    let check_predecessor = case != ReconnectCase::Room;
                    let signing = check_predecessor
                        .then(super::staff_fixtures::Signing::new)
                        .transpose()?;
                    if let Some(signing) = &signing {
                        signing.bootstrap(h).await?;
                    }
                    {
                        let evidence = RecoverySource::start(h).await?;
                        let (node, mut recipient) = world::admit_second_node(h).await?;
                        let seal = h.recovery.seal_current().map_err(debug)?;
                        let authority = h
                            .root
                            .open_character_authority(&seal)
                            .await
                            .map_err(debug)?;
                        let mut sender = Dependencies::new()?;
                        let mut fence = super::fixture::fence(1)?.item_fence();
                        fence.character_lease_generation = 2;
                        sender.admitted.item_fence = Some(fence);
                        {
                            let mut runtime = sender.runtime.lock().await;
                            runtime
                                .initialize_first_entry_position(sender.actor)
                                .map_err(debug)?;
                            runtime
                                .bind_attacker_lease(
                                    sender.actor,
                                    sender.admitted.game_session_id,
                                    CharacterLease::new(
                                        CharacterId::decode(&id(41)).map_err(debug)?,
                                        2,
                                    )
                                    .map_err(debug)?,
                                )
                                .map_err(debug)?;
                        }
                        sender.admitted.first_entry = FirstEntryOutcome::Positioned;
                        let selected = SelectedCapabilities::select(
                            BUNDLE_WORLD_OFFERED_CAPABILITIES,
                            &[6, 7, 42, 80],
                        )
                        .ok_or("private chat capabilities")?;
                        sender.admitted.continuity.selected_capabilities = selected;
                        recipient.admitted.continuity.selected_capabilities = selected;
                        let (consumer, clock, _, _) = purchase_fixture::current(id(40));
                        let premium = SpellPremiumCoordinator::new(
                            consumer,
                            Some(clock),
                            None,
                            Some(h.root.clone()),
                        );
                        let mut owner = sender.owner(h, &authority);
                        owner.evidence = &evidence.evidence;
                        owner.premium_coordinator = Some(&premium);
                        let target_root = h.independent_root()?;
                        assert!(target_root.maintain_ready_once().await?);
                        let target_authority = target_root
                            .open_character_authority(&seal)
                            .await
                            .map_err(debug)?;
                        let (consumer, clock, _, _) =
                            purchase_fixture::current(id(world::RECIPIENT_ACCOUNT));
                        let peer_premium = SpellPremiumCoordinator::new(
                            consumer,
                            Some(clock),
                            None,
                            Some(target_root.clone()),
                        );
                        if case == ReconnectCase::GhostAtRecipientLimit
                            && let Some(signing) = &signing
                        {
                            target_root
                                .configure_staff(Some(signing.config.clone()))
                                .await?;
                        }
                        let mut target = recipient.owner(h, &target_authority);
                        target.premium_coordinator = Some(&peer_premium);
                        target.root = &target_root;
                        target.holder = &node;
                        sender.initialize(&owner).await;
                        recipient.initialize(&target).await;
                        target
                            .chat_admit(recipient.actor, recipient.admitted.game_session_id)
                            .await;
                        target
                            .public_chat_admit(recipient.admitted, chat::ChatRoomSet::default())
                            .await;
                        target.private_channel_admit(recipient.admitted, true).await;

                        let admitted = lose_ack_and_resume(
                            &owner,
                            sender.admitted,
                            ChatIntent::PrivateChannel(Room::Create),
                            92,
                            CommitSignal::Receipt(h),
                        )
                        .await?;
                        let room = owner
                            .root
                            .read_private_channel_list(
                                owner.character,
                                owner.holder,
                                admitted.item_fence.ok_or("resumed owner fence")?,
                            )
                            .await?
                            .ok_or("resumed owner projection")?
                            .list
                            .own_channel
                            .ok_or("replayed room")?;
                        let admitted = lose_ack_and_resume(
                            &owner,
                            admitted,
                            ChatIntent::PrivateChannel(Room::Invite {
                                name: world::RECIPIENT_NAME.into(),
                            }),
                            93,
                            CommitSignal::Receipt(h),
                        )
                        .await?;
                        let invite = target
                            .private_channel_list(recipient.admitted)
                            .await
                            .ok_or("resumed invitation projection")?;
                        assert_eq!(
                            invite
                                .invited
                                .iter()
                                .map(|entry| entry.channel_id)
                                .collect::<Vec<_>>(),
                            [room]
                        );
                        for (sql, count) in [
                            ("SELECT count(*) FROM game_private_chat_channels", 1_i64),
                            ("SELECT count(*) FROM game_private_chat_members", 2),
                            ("SELECT count(*) FROM game_private_chat_receipts", 2),
                        ] {
                            assert_eq!(
                                sqlx::query_scalar::<_, i64>(sql).fetch_one(&h.pool).await?,
                                count
                            );
                        }

                        let keys = RelayKeyRing::new(vec![RelayKey::new(1, 0, [19; 32])])
                            .map_err(debug)?;
                        let options = h
                            .root
                            .chat_relay_connect_options()
                            .ok_or("relay endpoint")?;
                        let left = Arc::new(
                            ChatRelay::new_for_chat_fixture(keys.clone(), id(42), options.clone())
                                .map_err(debug)?,
                        );
                        let right = Arc::new(
                            ChatRelay::new_for_chat_fixture(keys, id(42), options)
                                .map_err(debug)?,
                        );
                        owner.states.chat.install_relay(left.clone());
                        target.states.chat.install_relay(right.clone());
                        let stop = CancellationToken::new();
                        let mut listeners = std::pin::pin!(join_two(
                            left.run(&owner.states.chat, &stop),
                            right.run(&target.states.chat, &stop),
                        ));
                        let mut scenario = std::pin::pin!(async {
                            while !left.is_ready() || !right.is_ready() {
                                tokio::task::yield_now().await;
                            }
                            let channel = crate::chat::relay::channel_name(
                                &crate::durability::guild_chat_fixture::uuid(id(42)),
                            )
                            .map_err(debug)?;
                            let mut audit =
                                sqlx::postgres::PgListener::connect_with(&h.pool).await?;
                            audit.listen(&channel).await?;
                            let text = "deliver once across reconnect";
                            let resumed = lose_ack_and_resume(
                                &owner,
                                admitted,
                                ChatIntent::Private {
                                    recipient_name: world::RECIPIENT_NAME.into(),
                                    text: text.into(),
                                },
                                94,
                                CommitSignal::Notification(&mut audit),
                            )
                            .await?;
                            sqlx::query("SELECT pg_notify($1,'barrier')")
                                .bind(&channel)
                                .execute(&h.pool)
                                .await?;
                            assert_eq!(audit.recv().await?.payload(), "barrier");
                            let line = loop {
                                if let Some(line) =
                                    target.chat_next_bound(recipient.admitted, &mut 64).await
                                {
                                    break line;
                                }
                                tokio::task::yield_now().await;
                            };
                            assert_eq!(
                                line,
                                ChatLine::Private {
                                    speaker_name: "Fixture Hero".into(),
                                    text: text.into()
                                }
                            );
                            target
                                .chat_delivered(recipient.admitted.game_session_id)
                                .await;
                            assert!(
                                target
                                    .chat_next_bound(recipient.admitted, &mut 64)
                                    .await
                                    .is_none()
                            );
                            let reply = "only the replacement can read this";
                            let (mut server, mut peer) = Wire::new(recipient.admitted);
                            let serve = async {
                                let _ = serve_admitted(
                                    &mut server,
                                    recipient.admitted,
                                    &target,
                                    IDLE_LIVENESS,
                                )
                                .await;
                                server.shutdown().await?;
                                Ok::<_, Box<dyn std::error::Error>>(())
                            };
                            let send = async {
                                peer.snapshot().await?;
                                peer.command(
                                    ChatIntent::Private {
                                        recipient_name: "Fixture Hero".into(),
                                        text: reply.into(),
                                    },
                                    ChatDisposition::Ok,
                                )
                                .await?;
                                drop(peer);
                                Ok::<_, Box<dyn std::error::Error>>(())
                            };
                            tokio::try_join!(serve, send)?;
                            while owner
                                .states
                                .chat
                                .peek_line(resumed.game_session_id)
                                .is_none()
                            {
                                tokio::task::yield_now().await;
                            }
                            if check_predecessor {
                                assert_eq!(
                                    owner.chat_next_bound(sender.admitted, &mut 64).await,
                                    None,
                                    "the predecessor must leave the new tell at the queue head",
                                );
                            }
                            assert_eq!(
                                owner.chat_next_bound(resumed, &mut 64).await,
                                Some(ChatLine::Private {
                                    speaker_name: world::RECIPIENT_NAME.into(),
                                    text: reply.into()
                                }),
                            );
                            owner.chat_delivered(resumed.game_session_id).await;
                            assert!(owner.chat_next_bound(resumed, &mut 64).await.is_none());
                            if let Some(signing) = &signing {
                                mark_ghost(signing, &owner, resumed).await?;
                                if case == ReconnectCase::GhostAtRecipientLimit {
                                    check_ghost_tell_at_limit(
                                        &target,
                                        recipient.admitted,
                                        recipient.actor,
                                    )
                                    .await?;
                                } else {
                                    check_ghost_tell(
                                        &owner,
                                        resumed,
                                        &target,
                                        recipient.admitted,
                                        recipient.actor,
                                    )
                                    .await?;
                                }
                            } else {
                                check_resumed_room_target(
                                    h,
                                    &owner,
                                    resumed,
                                    &target,
                                    recipient.admitted,
                                )
                                .await?;
                            }
                            Ok::<_, Box<dyn std::error::Error>>(())
                        });
                        tokio::time::timeout(
                            Duration::from_secs(90),
                            std::future::poll_fn(|cx| {
                                let _ = listeners.as_mut().poll(cx);
                                scenario.as_mut().poll(cx)
                            }),
                        )
                        .await??;
                    }
                    Ok(())
                })
                .await?;
                eprintln!("POSTGRES_CASE_COMPLETED {case_name}");
                Ok(())
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "private chat recovery scenario panicked")?
        .map_err(Into::into)
}

enum CommitSignal<'a> {
    Receipt(&'a Harness),
    Notification(&'a mut sqlx::postgres::PgListener),
}
async fn lose_ack_and_resume(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    intent: ChatIntent,
    nonce: u8,
    committed: CommitSignal<'_>,
) -> TestResult<AdmittedSession> {
    use super::house_transfer_fixtures::{RecoverySource, resume_same_session};
    use crate::gameplay_transport::connection::{
        ConnectionEnd, ControlLossResult, FreshAdmissionAuthority,
    };
    let id = admitted.continuity.next_command_id;
    let (mut server, mut peer) = Wire::new(admitted);
    let serve = async {
        let end = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await;
        server.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>(end)
    };
    let disconnect = async {
        peer.snapshot().await?;
        peer.send(id, &intent).await?;
        match committed {
            CommitSignal::Notification(audit) => {
                assert!(!audit.recv().await?.payload().is_empty());
            }
            CommitSignal::Receipt(h) => loop {
                let committed: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM game_private_chat_receipts WHERE game_session_id=encode($1,'hex')::uuid AND command_id=$2::text::numeric)",
            )
            .bind(admitted.game_session_id.as_bytes().as_slice())
            .bind(id.to_string())
            .fetch_one(&h.pool).await?;
                if committed {
                    break;
                }
                tokio::task::yield_now().await;
            },
        }
        // Drop the transport while the peer still has not read CommandResult.
        drop(peer);
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (ConnectionEnd::AdmittedThenDisconnected(ended), ()) =
        tokio::time::timeout(Duration::from_secs(15), async {
            tokio::try_join!(serve, disconnect)
        })
        .await??
    else {
        return Err("expected transport loss after room commit".into());
    };

    assert_eq!(
        owner.lose_control(ended, Duration::ZERO, None).await,
        ControlLossResult::Recorded
    );
    let current = resume_same_session(
        owner,
        ended.game_session_id,
        &RecoverySource::token(nonce)?,
        nonce,
        ended.continuity.selected_capabilities.as_slice(),
    )
    .await?;
    assert_eq!(current.game_session_id, admitted.game_session_id);
    assert_eq!(
        current.continuity.connection_generation,
        admitted.continuity.connection_generation + 1
    );
    let (mut server, mut peer) = Wire::new(current);
    let serve = async {
        let end = serve_admitted(&mut server, current, owner, IDLE_LIVENESS).await;
        server.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>(end)
    };
    let replay = async {
        peer.snapshot().await?;
        peer.send(id, &intent).await?;
        let (status, reply) = peer.reply(id).await?;
        assert_eq!(status, CommandStatus::DuplicateReplay);
        assert_eq!(
            reply,
            chat::ChatIntentResult {
                disposition: ChatDisposition::Ok,
                wait_seconds: 0
            }
        );
        drop(peer);
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (ConnectionEnd::AdmittedThenDisconnected(replayed), ()) =
        tokio::time::timeout(Duration::from_secs(15), async {
            tokio::try_join!(serve, replay)
        })
        .await??
    else {
        return Err("expected resumed room controller".into());
    };
    Ok(replayed)
}

fn replay_recipient_chat_frames(frames: &[Vec<u8>]) -> TestResult {
    use oteryn_client_ui::chat::{
        ChannelTab, ChatPanel, ConsoleTab, open_conversation, panel_text,
    };

    let mut panel = ChatPanel {
        selected: true,
        ..ChatPanel::default()
    };
    let room = ChannelTab::Private(100);
    let tell = ChannelTab::Conversation("Fixture Hero".into());
    let mut saw_exclusion = false;

    for frame in frames {
        let envelope = decode_wire_envelope(frame).map_err(debug)?;
        assert_eq!(envelope.message_type(), MessageType::StateDelta);
        let delta = decode_state_delta(envelope.payload()).map_err(debug)?;
        assert_eq!(delta.domain_id, chat::STATE_DOMAIN_CHAT);
        match delta.delta_type {
            private_channel::DELTA_TYPE_CHAT_CHANNEL_LIST_V1 => {
                let list = private_channel::decode_channel_list(delta.payload).map_err(debug)?;
                if list.invited.is_empty() && panel.console.channels.contains(&room) {
                    assert!(panel.console.tab_unread(Some(&room)));
                    assert!(panel.console.tab_unread(Some(&tell)));
                    assert!(!panel.console.tab_unread(None));
                    panel.console.open_channel(room.clone());
                    let text = panel_text(&panel);
                    assert!(text.contains("Fixture Hero: in the room"));
                    assert!(!text.contains("only for you"));
                    assert!(!panel.console.tab_unread(Some(&room)));
                    assert!(panel.console.tab_unread(Some(&tell)));
                    panel.console.select(ConsoleTab::All);
                    saw_exclusion = true;
                }
                panel.console.sync_private(Some(&list));
                if !list.invited.is_empty() && !panel.console.channels.contains(&room) {
                    assert!(open_conversation(&mut panel, "Fixture Hero"));
                    panel.console.open_channel(room.clone());
                    panel.console.select(ConsoleTab::All);
                }
            }
            chat::DELTA_TYPE_CHAT_LINE_V1 => {
                let line = chat::decode_chat_line(delta.payload).map_err(debug)?;
                panel.console.receive_line(&line, world::RECIPIENT_NAME);
                panel.lines.push(line);
            }
            _ => {}
        }
    }

    assert!(saw_exclusion);
    assert_eq!(
        panel.console.channels.as_slice(),
        std::slice::from_ref(&tell)
    );
    assert_eq!(panel.console.current, None);
    assert!(!panel.console.tab_unread(Some(&room)));
    assert!(panel.console.tab_unread(Some(&tell)));
    panel.console.open_channel(tell.clone());
    assert!(!panel.console.tab_unread(Some(&tell)));
    let text = panel_text(&panel);
    assert!(text.contains("Fixture Hero: only for you"));
    assert!(!text.contains("in the room"));
    Ok(())
}

async fn check_resumed_room_target(
    h: &Harness,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    resumed: AdmittedSession,
    target: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    peer: AdmittedSession,
) -> TestResult {
    target.private_channel_admit(peer, true).await;
    assert_eq!(
        target
            .private_channel_command(peer, 201, &Room::Create)
            .await
            .ok_or("peer create")?
            .disposition,
        ChatDisposition::Ok,
    );
    let channel_id = target
        .private_channel_list(peer)
        .await
        .and_then(|list| list.own_channel)
        .ok_or("peer room")?;
    let name = "Fixture Hero".to_owned();
    assert_eq!(
        target
            .private_channel_command(peer, 202, &Room::Invite { name: name.clone() })
            .await
            .ok_or("resumed target invite")?
            .disposition,
        ChatDisposition::Ok,
    );
    assert_eq!(
        owner
            .private_channel_command(resumed, 203, &Room::Join { channel_id })
            .await
            .ok_or("join peer room")?
            .disposition,
        ChatDisposition::Ok,
    );
    assert_eq!(
        target
            .private_channel_command(peer, 204, &Room::Exclude { name })
            .await
            .ok_or("resumed target exclude")?
            .disposition,
        ChatDisposition::Ok,
    );
    let members: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_private_chat_members WHERE channel_id=$1 AND game_session_id=encode($2,'hex')::uuid"
    ).bind(i32::from(channel_id)).bind(resumed.game_session_id.as_bytes().as_slice())
        .fetch_one(&h.pool).await?;
    assert_eq!(members, 0);
    Ok(())
}

async fn mark_ghost(
    signing: &super::staff_fixtures::Signing,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    use super::staff_fixtures::{canonical, hex, sha};
    use crate::durability::staff::rules;
    use oteryn_protocol_oteryn::staff as wire;

    fn clock() -> Option<(u64, u64)> {
        let now = u64::try_from(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .ok()?
                .as_millis(),
        )
        .ok()?;
        Some((now, now))
    }
    let fence = admitted.item_fence.ok_or("ghost fence")?;
    let now = clock().ok_or("staff clock")?.0;
    let name = hex(fence.character_id.as_bytes());
    let mut head = signing.config.newest_activation_sha256.clone();
    for (seq, operation, action) in [
        (
            2,
            90,
            rules::Action::Inspect {
                character_id: name.clone(),
            },
        ),
        (
            3,
            91,
            rules::Action::Ghost {
                character_id: name,
                enabled: true,
            },
        ),
    ] {
        let request = signing.request(seq, &head, operation, now, action);
        let bytes = canonical(&request)?;
        let result = owner
            .root
            .submit_staff_tools(
                owner.character,
                owner.holder,
                fence,
                signing.sign(&bytes, false)?,
                false,
                clock,
            )
            .await?
            .ok_or("staff request result")?;
        assert_eq!(wire::decode_result(&result)?.code, wire::StaffCode::Ok);
        head = sha(&bytes);
    }
    owner
        .root
        .ack_staff_world_effect(owner.character, owner.holder, fence, &hex(&id(91)), true)
        .await?;
    assert!(
        owner
            .root
            .staff_live_status(owner.character, owner.holder, fence)
            .await?
            .ghost
    );
    Ok(())
}

async fn check_ghost_tell(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    resumed: AdmittedSession,
    target: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    peer: AdmittedSession,
    actor: crate::foundation::ExactActorRef,
) -> TestResult {
    use crate::gameplay_transport::connection::FreshAdmissionAuthority;

    let text = "quiet delivery after reconnect";
    assert_eq!(
        dispatch_tell(target, peer, actor, 201, "Fixture Hero", text).await?,
        ChatIntentResult {
            disposition: ChatDisposition::NotOnline,
            wait_seconds: 0
        },
    );
    let delivered = loop {
        if let Some(line) = owner.chat_next_bound(resumed, &mut 64).await {
            break line;
        }
        tokio::task::yield_now().await;
    };
    assert_eq!(
        delivered,
        ChatLine::Private {
            speaker_name: world::RECIPIENT_NAME.into(),
            text: text.into(),
        }
    );
    Ok(())
}

async fn check_ghost_tell_at_limit(
    target: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    peer: AdmittedSession,
    actor: crate::foundation::ExactActorRef,
) -> TestResult {
    let _clock = target.freeze_owner_clock_for_test();
    assert!(
        target
            .states
            .chat
            .seed_tell_recipient_limit(peer.game_session_id, target.owner_now())
    );
    let text = "check the recipient limit";
    let offline = dispatch_tell(target, peer, actor, 201, "Offline Player", text).await?;
    assert_eq!(offline.disposition, ChatDisposition::NotOnline);
    assert_eq!(
        dispatch_tell(target, peer, actor, 202, "Fixture Hero", text).await?,
        offline
    );
    // The hidden attempt cannot create a mute that would reveal it on the next Tell.
    assert_eq!(
        dispatch_tell(target, peer, actor, 203, "Offline Player", text).await?,
        offline
    );
    Ok(())
}

async fn dispatch_tell(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    peer: AdmittedSession,
    actor: crate::foundation::ExactActorRef,
    command: u64,
    recipient_name: &str,
    text: &str,
) -> TestResult<ChatIntentResult> {
    let payload = chat::encode_chat_intent(&ChatIntent::Private {
        recipient_name: recipient_name.into(),
        text: text.into(),
    })
    .map_err(debug)?;
    let (result, _) = crate::gameplay_transport::guild_chat::wire::dispatch(
        owner, peer, actor, command, &payload,
    )
    .await
    .map_err(|()| "tell encoding")?
    .ok_or("tell result")?;
    Ok(result)
}
