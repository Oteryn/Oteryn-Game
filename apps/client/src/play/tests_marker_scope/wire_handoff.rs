use super::{play_channel, run_session};
use crate::play::mailbox::lock;
use oteryn_foundation::CancellationToken;
use oteryn_session::test_support::wire::{self, DomainSnapshot};
use oteryn_session::{Admission, Session, read_frame, write_frame};
use std::time::Duration;
use tokio::io::DuplexStream;

#[path = "wire_handoff/analyser_supply.rs"]
mod analyser_supply;
#[path = "wire_handoff/house_scope.rs"]
mod house_scope;
#[path = "wire_handoff/reply_order.rs"]
mod reply_order;
#[path = "wire_handoff/server_details.rs"]
mod server_details;

type Error = Box<dyn std::error::Error + Send + Sync>;
const DEADLINE: Duration = Duration::from_secs(3);

fn id(marker: u8) -> [u8; 16] {
    let mut id = [marker; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    id
}

fn spatial(x: i32) -> Vec<u8> {
    wire::world_spatial::encode_world_spatial(&wire::world_spatial::WorldSpatialObservation {
        content_generation: [17; 32],
        actor_position: wire::world_spatial::ActorPosition { x, y: 0, floor: 0 },
    })
}

async fn snapshot(
    peer: &mut DuplexStream,
    sequence: u64,
    domains: &[DomainSnapshot<'_>],
) -> Result<(), Error> {
    let mut domains = domains.to_vec();
    let overlay = wire::world_object::encode_world_object_overlay_snapshot(&[])
        .map_err(|error| format!("{error:?}"))?;
    if domains.iter().any(|domain| domain.domain_id == 1) {
        domains.push(DomainSnapshot {
            domain_id: 2,
            revision: 1,
            snapshot_type: 1,
            payload: &overlay,
        });
        domains.sort_by_key(|domain| domain.domain_id);
    }
    for frame in wire::encode_single_chunk_snapshot(1, 1, sequence, &domains)? {
        write_frame(peer, &frame).await?;
    }
    Ok(())
}

async fn join(peer: &mut DuplexStream, caps: &[u32]) -> Result<(), Error> {
    read_frame(peer).await?;
    write_frame(
        peer,
        &wire::encode_server_accepted(&wire::ServerAcceptedValue {
            game_session_id: wire::GameSessionId::decode(&id(1))?,
            world_id: wire::WorldId::decode(&id(2))?,
            channel_id: wire::ChannelId::decode(&id(3))?,
            connection_generation: 1,
            current_server_sequence: 0,
            next_command_id: 1,
            schema_revision: 1,
            selected_capabilities: caps,
        })?,
    )
    .await?;
    use wire::world_spatial_entities as entities;
    let (snapshot_type, spatial) = if caps.contains(&entities::CAPABILITY_WORLD_SPATIAL_ENTITIES) {
        let position = wire::world_spatial::ActorPosition {
            x: 100,
            y: 0,
            floor: 0,
        };
        let own_identity = id(4);
        let snapshot = entities::WorldSpatialEntitiesSnapshot {
            content_generation: [17; 32],
            actor_position: position,
            own_identity,
            entities: vec![entities::WorldSpatialEntity {
                entity: entities::EntityRef {
                    identity: own_identity,
                    generation: 1,
                },
                kind: entities::EntityKind::Player,
                display_name: None,
                position,
                motion: None,
                detail: entities::EntityDetail::Actor {
                    direction: wire::world_spatial::StepDirection::South,
                    appearance_ref: 1,
                    health_percent: 100,
                },
            }],
        };
        (
            entities::SNAPSHOT_TYPE_WORLD_SPATIAL_ENTITIES_V2,
            entities::encode_world_spatial_entities_snapshot(&snapshot)
                .map_err(|error| format!("{error:?}"))?,
        )
    } else {
        (1, spatial(100))
    };
    let mut domains = vec![DomainSnapshot {
        domain_id: 1,
        revision: 1,
        snapshot_type,
        payload: &spatial,
    }];
    if caps.contains(&10) {
        domains.push(DomainSnapshot {
            domain_id: 15,
            revision: 1,
            snapshot_type: 1,
            payload: &[],
        });
    }
    let rooms = wire::chat::encode_chat_rooms(wire::chat::ChatRoomSet::default());
    if caps.contains(&wire::chat::CAPABILITY_CHAT_V1) {
        domains.push(DomainSnapshot {
            domain_id: wire::chat::STATE_DOMAIN_CHAT,
            revision: 1,
            snapshot_type: wire::chat::SNAPSHOT_TYPE_CHAT_V1,
            payload: &rooms,
        });
    }
    if caps.contains(&wire::zones_nologout::CAPABILITY_ZONES_NOLOGOUT_V1) {
        domains.push(DomainSnapshot {
            domain_id: 57,
            revision: 1,
            snapshot_type: 1,
            payload: wire::zones_nologout::SERVER_MESSAGES_EMPTY_SNAPSHOT,
        });
    }
    if caps.contains(&wire::presentation::CAPABILITY_AMBIENT_SOUND_V1) {
        domains.push(DomainSnapshot {
            domain_id: wire::presentation::STATE_DOMAIN_AMBIENT_SOUND,
            revision: 0,
            snapshot_type: 1,
            payload: &[],
        });
    }
    let quest = reply_order::quest_line()?;
    if caps.contains(&oteryn_client_runtime::quest_log::CAPABILITY_QUEST_LOG_V1) {
        domains.push(DomainSnapshot {
            domain_id: oteryn_client_runtime::quest_log::STATE_DOMAIN_QUEST_LOG,
            revision: 1,
            snapshot_type: 1,
            payload: &quest,
        });
    }
    if caps.contains(&oteryn_session::quick_loot::CAPABILITY_QUICK_LOOT_FILTER_SNAPSHOT_V1) {
        domains.push(house_scope::quick_loot_domain(&[
            8, 1, 18, 1, 17, 26, 1, 23,
        ]));
    }
    snapshot(peer, 0, &domains).await
}

async fn admit(client: DuplexStream, caps: &[u32]) -> Result<Session<DuplexStream>, Error> {
    Ok(Session::admit(
        client,
        Admission {
            appearance_items: None,
            schema_revision: 1,
            character_id: wire::CharacterId::decode(&id(4))?,
            admission_material: b"grant",
            client_build_id: "handoff-test",
            supported_capabilities: caps,
            deadline: DEADLINE,
        },
    )
    .await?)
}

fn scenario(
    test: impl std::future::Future<Output = Result<(), Error>> + Send + 'static,
) -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async { tokio::time::timeout(DEADLINE, test).await? })
        })?
        .join()
        .map_err(|_| "handoff thread failed")?
}

#[test]
fn legacy_step_invalidates_cyclopedia_speed_bonus() -> Result<(), Error> {
    step_invalidates_cyclopedia_speed_bonus(&[])
}

#[test]
fn entity_step_invalidates_cyclopedia_speed_bonus() -> Result<(), Error> {
    step_invalidates_cyclopedia_speed_bonus(&[
        wire::world_spatial_entities::CAPABILITY_WORLD_SPATIAL_ENTITIES,
    ])
}

fn step_invalidates_cyclopedia_speed_bonus(caps: &'static [u32]) -> Result<(), Error> {
    use wire::{world_spatial as spatial_wire, world_spatial_entities as entities};

    scenario(async {
        let (client, mut peer) = tokio::io::duplex(256 * 1024);
        let (session, joined) = tokio::join!(admit(client, caps), join(&mut peer, caps));
        joined?;
        let mut session = session?;
        let (link, _, outbox) = play_channel();
        outbox.map_initialize(None, Some(session.world_spatial().actor_position));
        lock(&link.mailbox).properties.cyclopedia_map.speed_bonus = Some(147);
        let position = spatial_wire::ActorPosition {
            x: 101,
            y: 0,
            floor: 0,
        };
        let (delta_type, payload) = if let Some(actors) = session.world_entities() {
            let own = *actors.iter().next().ok_or("missing own actor")?;
            let delta = entities::WorldSpatialEntitiesDelta {
                content_generation: [17; 32],
                actor_position: position,
                enter: vec![],
                update: vec![entities::WorldSpatialEntity { position, ..own }],
                leave: vec![],
            };
            (
                entities::DELTA_TYPE_WORLD_SPATIAL_ENTITIES_V2,
                entities::encode_world_spatial_entities_delta(&delta)
                    .map_err(|error| format!("{error:?}"))?,
            )
        } else {
            (1, spatial(position.x))
        };
        let reply = async {
            let frame = read_frame(&mut peer).await?;
            let command = wire::decode_wire_envelope(&frame)?.client_command(1)?;
            assert_eq!(
                command.command_type,
                spatial_wire::COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT
            );
            write_frame(
                &mut peer,
                &wire::encode_command_result(
                    1,
                    1,
                    command.command_id,
                    wire::CommandStatus::Accepted,
                    &spatial_wire::encode_step_result(spatial_wire::StepDisposition::Moved),
                )?,
            )
            .await?;
            write_frame(
                &mut peer,
                &wire::encode_state_delta(
                    1,
                    2,
                    spatial_wire::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
                    1,
                    2,
                    delta_type,
                    &payload,
                )?,
            )
            .await?;
            Ok::<(), Error>(())
        };
        let (outcome, replied) =
            tokio::join!(session.step(spatial_wire::StepDirection::East), reply);
        replied?;
        let outcome = outcome?;
        if caps.is_empty() {
            outbox.stepped(outcome);
        } else {
            // Exercise the entity event on its own, as with a server-driven move.
            outbox.push(session.take_events());
        }
        assert_eq!(link.cyclopedia_map_panel().speed_bonus, None);
        Ok(())
    })
}

#[test]
fn house_transfer_discards_queued_source_step_and_cancels_probe() -> Result<(), Error> {
    use oteryn_session::property_services::house_transfer as house;
    scenario(async {
        let caps = &[86];
        let (client, mut peer) = tokio::io::duplex(256 * 1024);
        let (session, joined) = tokio::join!(admit(client, caps), join(&mut peer, caps));
        joined?;
        let (link, commands, outbox) = play_channel();
        let probe = CancellationToken::new();
        lock(&link.mailbox).channel_probe_cancel = Some(probe.clone());
        let task = tokio::spawn(run_session(session?, commands, outbox));
        while !link.house_transfer_panel().selected {
            tokio::task::yield_now().await;
        }
        let key = "oteryn:content.house.test";
        link.house_transfer_edit(0, key.into());
        link.house_transfer_request(oteryn_client_ui::house_transfer::Intent::Enter);
        let received = read_frame(&mut peer).await?;
        let command = wire::decode_wire_envelope(&received)?.client_command(1)?;
        assert_eq!(command.command_type, house::COMMAND_TYPE_HOUSE_TRANSFER);
        link.request(crate::input::StepDir::North);
        let ack = house::encode_house_transfer_ack(&house::HouseTransferAck {
            transfer: id(9),
            session: id(5),
            world: id(2),
            channel: id(3),
            house: Some(key.into()),
            scope_generation: 2,
            connection_generation: 1,
            lease_generation: 2,
            selection: caps.to_vec(),
            position: [200, 0, 0],
        })
        .map_err(|error| format!("{error:?}"))?;
        write_frame(
            &mut peer,
            &wire::encode_command_result(
                1,
                1,
                command.command_id,
                wire::CommandStatus::Accepted,
                &ack,
            )?,
        )
        .await?;
        snapshot(
            &mut peer,
            1,
            &[
                DomainSnapshot {
                    domain_id: 1,
                    revision: 1,
                    snapshot_type: 1,
                    payload: &spatial(200),
                },
                DomainSnapshot {
                    domain_id: 51,
                    revision: 1,
                    snapshot_type: 1,
                    payload: &ack,
                },
            ],
        )
        .await?;
        assert!(link.house_transfer_panel().pending);
        tokio::select! {
            frame = read_frame(&mut peer) => {
                let frame = frame?;
                let actual = wire::decode_wire_envelope(&frame)?.client_command(1)?.command_type;
                assert_eq!(actual, house::COMMAND_TYPE_HOUSE_TRANSFER, "queued source step reached the House destination");
            }
            () = probe.cancelled() => {}
        }
        drop(link);
        task.await?;
        Ok(())
    })
}

#[test]
fn activity_handoff_restores_destination_quick_loot_filters() -> Result<(), Error> {
    use oteryn_session::activity_scope::{
        ActivityScope, ActivityScopeSnapshot, encode_activity_scope,
    };
    use oteryn_session::quick_loot::{
        CAPABILITY_QUICK_LOOT_FILTER_SNAPSHOT_V1, CAPABILITY_QUICK_LOOT_V1, QuickLootFilterMode,
        QuickLootFilterSnapshot, encode_quick_loot_filter_snapshot,
    };
    scenario(async {
        let caps = &[
            CAPABILITY_QUICK_LOOT_V1,
            117,
            CAPABILITY_QUICK_LOOT_FILTER_SNAPSHOT_V1,
        ];
        let (client, mut peer) = tokio::io::duplex(256 * 1024);
        let (session, joined) = tokio::join!(admit(client, caps), join(&mut peer, caps));
        joined?;
        let (link, commands, outbox) = play_channel();
        let task = tokio::spawn(run_session(session?, commands, outbox));
        while !link.quick_loot_panel().selected && !task.is_finished() {
            tokio::task::yield_now().await;
        }
        assert_eq!(
            link.quick_loot_panel().active_filter_mode,
            Some(QuickLootFilterMode::Skip)
        );

        let scope = encode_activity_scope(&ActivityScopeSnapshot {
            handoff: id(9),
            source_session: id(1),
            session: id(5),
            scope: ActivityScope::Instance {
                world: id(2),
                instance: id(6),
            },
            scope_generation: 2,
            connection_generation: 1,
            lease_generation: 2,
            selection: caps.to_vec(),
            requires_ack: false,
        })
        .map_err(|error| format!("{error:?}"))?;
        let scope = DomainSnapshot {
            domain_id: 99,
            revision: 1,
            snapshot_type: 1,
            payload: &scope,
        };
        let expected = QuickLootFilterSnapshot {
            active_mode: QuickLootFilterMode::Accept,
            skipped_definition_refs: [43].into(),
            accepted_definition_refs: [53].into(),
        };
        let payload =
            encode_quick_loot_filter_snapshot(&expected).map_err(|error| format!("{error:?}"))?;
        snapshot(&mut peer, 1, std::slice::from_ref(&scope)).await?;
        snapshot(
            &mut peer,
            0,
            &[
                DomainSnapshot {
                    domain_id: 1,
                    revision: 1,
                    snapshot_type: 1,
                    payload: &spatial(200),
                },
                scope,
                house_scope::quick_loot_domain(&payload),
            ],
        )
        .await?;
        while lock(&link.mailbox).pushed.scope_session != Some(id(5)) && !task.is_finished() {
            tokio::task::yield_now().await;
        }
        assert_eq!(lock(&link.mailbox).pushed.scope_session, Some(id(5)));
        let mut view = super::view()?;
        view.tick(&link).map_err(|error| format!("{error:?}"))?;
        while !link.quick_loot_panel().selected && !task.is_finished() {
            tokio::task::yield_now().await;
        }
        let panel = link.quick_loot_panel();
        assert_eq!(panel.active_filter_mode, Some(expected.active_mode));
        assert_eq!(panel.skipped, expected.skipped_definition_refs);
        assert_eq!(panel.accepted, expected.accepted_definition_refs);
        drop(link);
        task.await?;
        Ok(())
    })
}

#[test]
fn idle_handoff_discards_queued_source_modal_answer() -> Result<(), Error> {
    use oteryn_client_runtime::server_modal::{Dialog, Reply};
    use oteryn_session::activity_scope::{
        ActivityScope, ActivityScopeSnapshot, encode_activity_scope,
    };
    scenario(async {
        let caps = &[117, 450];
        let (client, mut peer) = tokio::io::duplex(256 * 1024);
        let (session, joined) = tokio::join!(admit(client, caps), join(&mut peer, caps));
        joined?;
        let (link, commands, outbox) = play_channel();
        link.use_shared_frontend();
        let task = tokio::spawn(run_session(session?, commands, outbox));
        let received = read_frame(&mut peer).await?;
        let command = wire::decode_wire_envelope(&received)?.client_command(1)?;
        let dialog = Reply::Dialog(Dialog {
            id: 73,
            title: "Source only".into(),
            message: "Choose".into(),
            choices: vec![],
            buttons: vec![(4, "OK".into())],
            default_button: None,
            cancel_button: None,
            image: None,
        })
        .encode()
        .map_err(|error| format!("{error:?}"))?;
        write_frame(
            &mut peer,
            &wire::encode_command_result(
                1,
                1,
                command.command_id,
                wire::CommandStatus::Accepted,
                &dialog,
            )?,
        )
        .await?;
        let source = loop {
            if let Some(source) = link.server_modal_panel() {
                break source;
            }
            tokio::task::yield_now().await;
        };
        let scope = encode_activity_scope(&ActivityScopeSnapshot {
            handoff: id(9),
            source_session: id(1),
            session: id(5),
            scope: ActivityScope::Instance {
                world: id(2),
                instance: id(6),
            },
            scope_generation: 2,
            connection_generation: 1,
            lease_generation: 2,
            selection: caps.to_vec(),
            requires_ack: false,
        })
        .map_err(|error| format!("{error:?}"))?;
        snapshot(
            &mut peer,
            2,
            &[DomainSnapshot {
                domain_id: 99,
                revision: 1,
                snapshot_type: 1,
                payload: &scope,
            }],
        )
        .await?;
        assert!(link.server_modal_submit(
            source.revision,
            oteryn_client_runtime::server_modal::Answer {
                dialog_id: 73,
                button_id: 4,
                choice_id: None,
            },
            Default::default()
        ));
        snapshot(
            &mut peer,
            1,
            &[
                DomainSnapshot {
                    domain_id: 1,
                    revision: 1,
                    snapshot_type: 1,
                    payload: &spatial(200),
                },
                DomainSnapshot {
                    domain_id: 99,
                    revision: 1,
                    snapshot_type: 1,
                    payload: &scope,
                },
            ],
        )
        .await?;
        while !lock(&link.mailbox).scope_pending {
            tokio::task::yield_now().await;
        }
        // The same current-thread runtime has run the next poll up to its first await.
        assert!(
            link.server_modal_panel().is_none(),
            "source modal was republished in destination"
        );
        let mut view = super::view()?;
        view.tick(&link).map_err(|error| format!("{error:?}"))?;
        while lock(&link.mailbox).scope_initialize {
            tokio::task::yield_now().await;
        }
        link.request(crate::input::StepDir::East);
        let received = read_frame(&mut peer).await?;
        let command = wire::decode_wire_envelope(&received)?.client_command(1)?;
        assert_eq!(
            command.command_type, 1,
            "queued source modal answer reached the destination"
        );
        drop(peer);
        drop(link);
        task.await?;
        Ok(())
    })
}

#[test]
fn private_message_received_before_activity_presentation_opens_unread_tab() -> Result<(), Error> {
    use super::super::{session_initialize, session_stepper::publish};
    use oteryn_client_ui::chat::ChannelTab;
    use oteryn_session::activity_scope::{
        ActivityScope, ActivityScopeSnapshot, STATE_DOMAIN_ACTIVITY_SCOPE, encode_activity_scope,
    };
    use wire::chat::{self, line_extended};

    scenario(async {
        tokio::time::pause();
        let caps = [
            chat::CAPABILITY_CHAT_V1,
            117,
            line_extended::CAPABILITY_CHAT_LINE_SEQUENCE_V1,
        ];
        let (client, mut peer) = tokio::io::duplex(64 * 1024);
        let (session, joined) = tokio::join!(admit(client, &caps), join(&mut peer, &caps));
        joined?;
        let mut session = session?;
        let mut view = super::super::PlayView::from_join(session.join_snapshot())?;
        let (link, _commands, outbox) = play_channel();
        crate::play::mailbox::lock(&link.mailbox)
            .chat
            .console
            .filters
            .auto_private_tabs = true;
        // The presentation applies the player's own choice.
        let mut preferences = view.preferences().clone();
        preferences.console.auto_private_tabs = true;
        view.set_preferences(preferences)
            .map_err(|error| format!("{error:?}"))?;
        let mut held = Vec::new();
        session_initialize::initialize_admission(&session, &outbox)?;
        assert!(!publish(&mut session, &outbox, &mut held));

        let scope = encode_activity_scope(&ActivityScopeSnapshot {
            handoff: id(9),
            source_session: id(1),
            session: id(5),
            scope: ActivityScope::Instance {
                world: id(2),
                instance: id(6),
            },
            scope_generation: 2,
            connection_generation: 1,
            lease_generation: 2,
            selection: caps.to_vec(),
            requires_ack: false,
        })
        .map_err(|error| format!("{error:?}"))?;
        let scope_domain = DomainSnapshot {
            domain_id: STATE_DOMAIN_ACTIVITY_SCOPE,
            revision: 1,
            snapshot_type: 1,
            payload: &scope,
        };
        snapshot(&mut peer, 1, &[scope_domain]).await?;
        snapshot(
            &mut peer,
            0,
            &[
                DomainSnapshot {
                    domain_id: 1,
                    revision: 1,
                    snapshot_type: 1,
                    payload: &spatial(200),
                },
                DomainSnapshot {
                    domain_id: chat::STATE_DOMAIN_CHAT,
                    revision: 1,
                    snapshot_type: chat::SNAPSHOT_TYPE_CHAT_V1,
                    payload: &chat::encode_chat_rooms(chat::ChatRoomSet::default()),
                },
                scope_domain,
            ],
        )
        .await?;
        let idle_slice = Duration::from_millis(20);
        session.service_liveness(idle_slice).await?;
        assert_eq!(
            session.activity_scope().map(|scope| scope.session),
            Some(id(5))
        );
        assert!(publish(&mut session, &outbox, &mut held));

        let mut payload = chat::encode_chat_line(&chat::ChatLine::Private {
            speaker_name: "Alice".into(),
            text: "Hello from the destination.".into(),
        })
        .map_err(|error| format!("{error:?}"))?;
        line_extended::append_line_sequence(&mut payload, 1)
            .map_err(|error| format!("{error:?}"))?;
        write_frame(
            &mut peer,
            &wire::encode_state_delta(
                1,
                1,
                chat::STATE_DOMAIN_CHAT,
                1,
                2,
                chat::DELTA_TYPE_CHAT_LINE_V1,
                &payload,
            )?,
        )
        .await?;
        session.service_liveness(idle_slice).await?;
        assert!(publish(&mut session, &outbox, &mut held));
        assert!(lock(&link.mailbox).scope_pending);
        assert_eq!(lock(&link.mailbox).chat.pending_lines, 1);
        let tab = ChannelTab::Conversation("Alice".into());
        assert!(!link.chat_panel().console.channels.contains(&tab));

        view.tick(&link).map_err(|error| format!("{error:?}"))?;
        assert!(outbox.scope_needs_initialize());
        session_initialize::initialize_scope(&session, &outbox)?;
        let console = link.chat_panel().console;
        assert!(console.channels.contains(&tab));
        assert!(
            console.tab_unread(Some(&tab)),
            "destination PM must mark its new tab unread"
        );
        assert!(!console.tab_unread(None));
        Ok(())
    })
}

#[test]
fn party_membership_notice_from_wire_retries_after_activity_scope_discards_queued_query()
-> Result<(), Error> {
    use oteryn_protocol_oteryn::boss_encounter::CAPABILITY_BOSS_ENCOUNTER_V1;
    use oteryn_protocol_oteryn::party::{
        self, CAPABILITY_PARTY_MEMBERSHIP_NOTICES_V1, CAPABILITY_PARTY_V1,
        COMMAND_TYPE_PARTY_QUERY, PartyDisposition, PartyMembershipChange, PartyMembershipNotice,
        PartyResult,
    };
    use oteryn_session::activity_scope::{
        ActivityScope, ActivityScopeSnapshot, encode_activity_scope,
    };
    use std::time::Instant;

    scenario(async {
        let caps = &[
            CAPABILITY_PARTY_V1,
            wire::zones_nologout::CAPABILITY_ZONES_NOLOGOUT_V1,
            CAPABILITY_BOSS_ENCOUNTER_V1,
            CAPABILITY_PARTY_MEMBERSHIP_NOTICES_V1,
        ];
        let (client, mut peer) = tokio::io::duplex(64 * 1024);
        let (session, joined) = tokio::join!(admit(client, caps), join(&mut peer, caps));
        joined?;
        let session = session?;
        let mut view = super::super::PlayView::from_join(session.join_snapshot())?;
        let (link, commands, outbox) = play_channel();
        let task = tokio::spawn(run_session(session, commands, outbox));
        while !link.party_panel().selected {
            tokio::task::yield_now().await;
        }
        view.tick(&link).map_err(|error| format!("{error:?}"))?;
        assert!(link.party_panel().pending.is_none());

        let bytes = party::encode_party_membership_notice(PartyMembershipNotice {
            member_handle: 9,
            change: PartyMembershipChange::Left,
        })
        .map_err(|error| format!("{error:?}"))?;
        write_frame(
            &mut peer,
            &wire::encode_state_delta(1, 1, 57, 1, 2, 2, &bytes)?,
        )
        .await?;
        while link.party_panel().pending.is_none() {
            view.tick(&link).map_err(|error| format!("{error:?}"))?;
            tokio::task::yield_now().await;
        }
        let refused =
            party::encode_party_result(&PartyResult::refused(PartyDisposition::Unavailable))
                .map_err(|error| format!("{error:?}"))?;
        for sequence in 2..=3 {
            let frame = read_frame(&mut peer).await?;
            let command = wire::decode_wire_envelope(&frame)?.client_command(1)?;
            assert_eq!(command.command_type, COMMAND_TYPE_PARTY_QUERY);
            assert!(command.payload.is_empty());
            write_frame(
                &mut peer,
                &wire::encode_command_result(
                    1,
                    sequence,
                    command.command_id,
                    wire::CommandStatus::Accepted,
                    &refused,
                )?,
            )
            .await?;
            while link.party_panel().pending.is_some() {
                tokio::task::yield_now().await;
            }
            assert!(link.party_panel().state.is_none());
            if sequence == 2 {
                link.party_notice_refresh(Instant::now() + Duration::from_secs(1));
            }
        }

        // Hold the loop in a source exchange while the third query is queued.
        link.request(crate::input::StepDir::North);
        let frame = read_frame(&mut peer).await?;
        assert_eq!(
            wire::decode_wire_envelope(&frame)?
                .client_command(1)?
                .command_type,
            1
        );
        let retry = Instant::now() + Duration::from_secs(2);
        link.party_notice_refresh(retry);
        assert!(link.party_panel().pending.is_some());

        let scope = encode_activity_scope(&ActivityScopeSnapshot {
            handoff: id(9),
            source_session: id(1),
            session: id(5),
            scope: ActivityScope::Instance {
                world: id(2),
                instance: id(6),
            },
            scope_generation: 2,
            connection_generation: 1,
            lease_generation: 2,
            selection: caps.to_vec(),
            requires_ack: false,
        })
        .map_err(|error| format!("{error:?}"))?;
        snapshot(
            &mut peer,
            4,
            &[DomainSnapshot {
                domain_id: 99,
                revision: 1,
                snapshot_type: 1,
                payload: &scope,
            }],
        )
        .await?;
        snapshot(
            &mut peer,
            0,
            &[
                DomainSnapshot {
                    domain_id: 1,
                    revision: 1,
                    snapshot_type: 1,
                    payload: &spatial(200),
                },
                DomainSnapshot {
                    domain_id: 57,
                    revision: 1,
                    snapshot_type: 1,
                    payload: wire::zones_nologout::SERVER_MESSAGES_EMPTY_SNAPSHOT,
                },
                DomainSnapshot {
                    domain_id: 99,
                    revision: 1,
                    snapshot_type: 1,
                    payload: &scope,
                },
            ],
        )
        .await?;
        while !lock(&link.mailbox).scope_pending {
            tokio::task::yield_now().await;
        }
        assert!(link.party_panel().pending.is_none());
        view.tick(&link).map_err(|error| format!("{error:?}"))?;
        while !link.party_panel().selected {
            tokio::task::yield_now().await;
        }
        link.party_notice_refresh(retry);
        assert!(
            link.party_panel().pending.is_some(),
            "discarded query spent the last attempt"
        );
        let frame = read_frame(&mut peer).await?;
        let command = wire::decode_wire_envelope(&frame)?.client_command(1)?;
        assert_eq!(command.command_id, 1);
        assert_eq!(command.command_type, COMMAND_TYPE_PARTY_QUERY);
        assert!(command.payload.is_empty());

        let mut roster = PartyResult::refused(PartyDisposition::Ok);
        roster.members.push(party::PartyEntry {
            channel: None,
            list: Vec::new(),
            handle: 7,
            name: "Remaining member".into(),
            leader: true,
            expires_at: 0,
            party_spell_remaining_ms: None,
        });
        let accepted = party::encode_party_result(&roster).map_err(|error| format!("{error:?}"))?;
        write_frame(
            &mut peer,
            &wire::encode_command_result(
                1,
                1,
                command.command_id,
                wire::CommandStatus::Accepted,
                &accepted,
            )?,
        )
        .await?;
        while link.party_panel().pending.is_some() {
            tokio::task::yield_now().await;
        }
        assert_eq!(link.party_panel().state, Some(roster));
        link.party_notice_refresh(retry + Duration::from_secs(1));
        assert!(
            link.party_panel().pending.is_none(),
            "accepted roster left a refresh owed"
        );
        drop(link);
        task.await?;
        Ok(())
    })
}
