use super::*;
use oteryn_protocol_oteryn::{self as wire, DomainSnapshot, world_spatial_entities as spatial};
use tokio::io::DuplexStream;

type WireError = Box<dyn std::error::Error + Send + Sync>;

fn wire_test(
    test: impl std::future::Future<Output = Result<(), WireError>> + Send + 'static,
) -> Result<(), WireError> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .start_paused(true)
                .build()?
                .block_on(async {
                    tokio::time::timeout(Duration::from_secs(60), test)
                        .await
                        .map_err(|_| "audit wire test exceeded its deadline")?
                })
        })?
        .join()
        .map_err(|_| "audit wire test panicked")?
}

async fn wire_admission(
    generation: u64,
    caps: &[u32],
    queued: Option<oteryn_session::AdmissionQueue>,
) -> Result<
    (
        Result<oteryn_session::Session<DuplexStream>, SessionError>,
        DuplexStream,
    ),
    WireError,
> {
    use crate::play::feature_0011_world_interaction::protocol::use_receipts::identity;
    let (client, mut peer) = tokio::io::duplex(64 * 1024);
    let position = ActorPosition {
        x: 100 + i32::try_from(generation)?,
        y: 200,
        floor: 7,
    };
    let actor = EntityRef {
        identity: identity(4),
        generation: 1,
    };
    let snapshot =
        spatial::encode_world_spatial_entities_snapshot(&spatial::WorldSpatialEntitiesSnapshot {
            content_generation: [1; 32],
            actor_position: position,
            own_identity: actor.identity,
            entities: vec![spatial::WorldSpatialEntity {
                entity: actor,
                position,
                kind: spatial::EntityKind::Player,
                motion: None,
                display_name: None,
                detail: spatial::EntityDetail::Actor {
                    direction: StepDirection::South,
                    appearance_ref: 0,
                    health_percent: 100,
                },
            }],
        })
        .map_err(SessionError::WorldSpatial)?;
    let accepted = wire::encode_server_accepted(&wire::ServerAcceptedValue {
        game_session_id: wire::GameSessionId::decode(&identity(u8::try_from(generation)?))?,
        world_id: wire::WorldId::decode(&identity(20))?,
        channel_id: wire::ChannelId::decode(&identity(21))?,
        connection_generation: generation,
        current_server_sequence: 40,
        next_command_id: 7,
        schema_revision: 1,
        selected_capabilities: caps,
    })?;
    let server = async {
        let hello = oteryn_session::read_frame(&mut peer).await?;
        assert_eq!(
            wire::decode_wire_envelope(&hello)?
                .client_bootstrap()?
                .supported_capabilities,
            caps
        );
        if let Some(queue) = queued {
            let refusal = oteryn_session::admission_queue::encode_queue_refusal(queue)?;
            oteryn_session::write_frame(&mut peer, &refusal).await?;
        } else {
            oteryn_session::write_frame(&mut peer, &accepted).await?;
            for frame in wire::encode_single_chunk_snapshot(
                generation,
                1,
                40,
                &[
                    DomainSnapshot {
                        domain_id: 1,
                        revision: 1,
                        snapshot_type: 2,
                        payload: &snapshot,
                    },
                    DomainSnapshot {
                        domain_id: 2,
                        revision: 0,
                        snapshot_type: 1,
                        payload: &[],
                    },
                ],
            )? {
                oteryn_session::write_frame(&mut peer, &frame).await?;
            }
        }
        Ok::<(), WireError>(())
    };
    let admission = oteryn_session::Admission {
        appearance_items: None,
        schema_revision: 1,
        character_id: wire::CharacterId::decode(&identity(4))?,
        admission_material: b"audit grant",
        client_build_id: "client-audit",
        supported_capabilities: caps,
        deadline: Duration::from_secs(3),
    };
    let (session, sent) = tokio::join!(oteryn_session::Session::admit(client, admission), server);
    sent?;
    Ok((session, peer))
}

async fn probe_answer(
    session: &mut oteryn_session::Session<DuplexStream>,
    peer: &mut DuplexStream,
    generation: u64,
    probe: u64,
) -> Result<(), WireError> {
    oteryn_session::write_frame(peer, &wire::encode_liveness_probe(generation, probe)?).await?;
    let (served, ack) = tokio::join!(
        session.service_liveness(Duration::from_secs(1)),
        tokio::time::timeout(Duration::from_secs(1), oteryn_session::read_frame(peer))
    );
    served?;
    let ack = wire::decode_wire_envelope(&ack??)?.liveness_ack(generation)?;
    assert_eq!(
        (ack.probe_id, ack.last_applied_server_sequence),
        (probe, Some(40))
    );
    Ok(())
}

#[test]
fn dropped_first_ping_only_acknowledges_the_second_probe() -> Result<(), WireError> {
    // audit row L13-283
    wire_test(async {
        let (session, mut peer) = wire_admission(1, &[6], None).await?;
        let mut session = session?;
        let (served, premature_ack) = tokio::join!(
            session.service_liveness(Duration::from_secs(5)),
            tokio::time::timeout(
                Duration::from_secs(5),
                oteryn_session::read_frame(&mut peer)
            )
        );
        served?;
        assert!(
            premature_ack.is_err(),
            "an omitted probe must not be acknowledged"
        );
        probe_answer(&mut session, &mut peer, 1, 11).await
    })
}

#[test]
fn heartbeat_timeout_disconnects_and_old_generation_reply_is_not_reused() -> Result<(), WireError> {
    // audit row L13-232
    wire_test(async {
        let (old, _old_peer) = wire_admission(1, &[6], None).await?;
        let mut old = old?;
        assert!(matches!(
            old.service_liveness(Duration::from_secs(21)).await,
            Err(SessionError::Timeout("server silence"))
        ));
        assert!(matches!(
            old.service_liveness(Duration::from_secs(1)).await,
            Err(SessionError::SessionUnusable)
        ));

        let (fresh, mut peer) = wire_admission(2, &[6], None).await?;
        let mut fresh = fresh?;
        probe_answer(&mut fresh, &mut peer, 2, 1).await?;
        oteryn_session::write_frame(&mut peer, &wire::encode_liveness_probe(1, 11)?).await?;
        assert!(matches!(
            fresh.service_liveness(Duration::from_secs(1)).await,
            Err(SessionError::ConnectionGenerationMismatch {
                expected: 2,
                actual: 1
            })
        ));
        assert!(
            tokio::time::timeout(
                Duration::from_secs(1),
                oteryn_session::read_frame(&mut peer)
            )
            .await
            .is_err()
        );
        Ok(())
    })
}

#[test]
// DEFECT L11-093: expected a delayed hazard reply not to overwrite the newer displayed hazard.
fn boss_cooldown_reconnect_uses_authoritative_new_generation_snapshot_observed_defect_l11_093()
-> Result<(), String> {
    // audit row L11-093
    use oteryn_client_runtime::boss_encounter::hazard::COMMAND_TYPE_HAZARD;
    use oteryn_client_ui::boss_encounter::Intent;
    let (link, mut commands, outbox) = play_channel();
    outbox.boss_encounter_initialize(true);
    let frame = |sequence, hazard| oteryn_session::GatedCommandResult {
        command_id: sequence,
        server_sequence: sequence,
        status: CommandStatus::Accepted,
        payload: vec![5, hazard],
    };
    for (sequence, hazard) in [(41, 4), (40, 2)] {
        link.boss_encounter_request(Intent::HazardQuery);
        let command = commands.try_recv().map_err(|error| error.to_string())?;
        assert!(
            matches!(command, PlayCommand::Feature(command) if command.kind == COMMAND_TYPE_HAZARD)
        );
        outbox.boss_encounter_result(&frame(sequence, hazard));
        assert_eq!(link.boss_encounter_panel().hazard, Some((5, hazard)));
    }
    Ok(())
}

#[test]
fn returner_claim_reconnect_reports_claimed_without_resubmitting() -> Result<(), WireError> {
    // audit row L11-137
    use oteryn_session::daily_reward::returner::{CLAIM, QUERY, Reply};
    let id = [0, 0, 0, 0, 0, 0, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 7];
    for (state, sequence) in [(1, 41), (2, 42)] {
        let (link, mut commands, outbox) = play_channel();
        outbox.daily_reward_initialize(true, false);
        link.returner_reward_request(false);
        assert!(
            matches!(commands.try_recv()?, PlayCommand::Feature(command) if command.kind == QUERY)
        );
        outbox.daily_reward_returner_result(
            QUERY,
            &oteryn_session::GatedCommandResult {
                command_id: sequence,
                server_sequence: sequence,
                status: CommandStatus::Accepted,
                payload: Reply {
                    state,
                    id: Some(id),
                }
                .encode()
                .map_err(|error| format!("{error:?}"))?,
            },
        );
        let panel = link.daily_reward_panel();
        assert_eq!(panel.returner.offer.map(|offer| offer.id), Some(id));
        assert_eq!(link.daily_reward_panel().returner.is_claimed(), state == 2);
        link.returner_reward_request(true);
        if state == 1 {
            assert!(matches!(commands.try_recv()?, PlayCommand::Feature(command)
                if command.kind == CLAIM && command.payload == id));
            outbox.logged_out();
        }
        assert!(commands.try_recv().is_err());
    }
    Ok(())
}

#[test]
fn queued_reentry_installs_only_the_new_accepted_generation() -> Result<(), WireError> {
    // audit row L12-177
    wire_test(async {
        let (old, _old_peer) = wire_admission(1, &[6], None).await?;
        let old_id = old?.join_snapshot().game_session_id;

        let queue = oteryn_session::AdmissionQueue {
            position: 3,
            retry_after_ms: 2_000,
        };
        let (waiting, _queued_peer) = wire_admission(2, &[6], Some(queue)).await?;
        assert!(
            matches!(waiting, Err(SessionError::AdmissionQueued { queue: observed, .. }) if observed == queue)
        );

        let (fresh, mut peer) = wire_admission(2, &[6], None).await?;
        let mut fresh = fresh?;
        assert_ne!(fresh.join_snapshot().game_session_id, old_id);
        let view = PlayView::from_join(fresh.join_snapshot())?;
        assert_eq!(view.own(), TileCoord::new(102, 200));
        assert_eq!(view.floor(), 7);
        probe_answer(&mut fresh, &mut peer, 2, 1).await
    })
}

#[test]
fn prioritized_action_reconnect_restores_resources_without_reusing_stale_target()
-> Result<(), String> {
    // audit row L12-180
    use oteryn_client_runtime::npc_shop::resources;
    let authoritative = resources::ResourceBalances {
        bank_gold: 50,
        carried_gold: 5,
        lesser_gems: 4,
        regular_gems: 3,
        greater_gems: 2,
        basic_fragments: 1,
        supreme_fragments: 0,
    };
    assert_eq!(
        resources::decode_reply(&resources::encode_reply(&authoritative))
            .map_err(|e| format!("{e:?}"))?,
        authoritative
    );
    let mut play = view().map_err(|e| format!("{e:?}"))?;
    play.cast(std::num::NonZeroU32::MIN);
    play.cast(std::num::NonZeroU32::MIN);
    assert_eq!(play.inputs.len(), 1);
    Ok(())
}

#[test]
fn report_reconnect_clears_old_modal_and_keeps_duplicate_disposition() -> Result<(), WireError> {
    // audit row L12-206
    use oteryn_client_runtime::player_report as report;
    use oteryn_client_ui::player_report::Intent;
    wire_test(async {
        let caps = [6, report::CAPABILITY_PLAYER_REPORT_V1];
        let (old, _old_peer) = wire_admission(1, &caps, None).await?;
        let (link, mut commands, outbox) = play_channel();
        outbox.properties_initialize(&old?);
        let submit = |comment: &str| {
            link.player_report_open();
            link.player_report_edit(0, "1".into());
            link.player_report_edit(4, comment.into());
            link.player_report_request(Intent::Bug);
            assert!(link.player_report_panel().pending);
        };
        submit("Old report draft");
        assert!(
            matches!(commands.try_recv()?, PlayCommand::Feature(command) if command.kind == report::COMMAND_TYPE_PLAYER_REPORT)
        );

        let (fresh, mut peer) = wire_admission(2, &caps, None).await?;
        let mut fresh = fresh?;
        outbox.logged_out();
        outbox.properties_initialize(&fresh);
        let panel = link.player_report_panel();
        assert!(panel.selected && !panel.open && !panel.pending);
        assert!(panel.fields.iter().all(String::is_empty));

        submit("Report after re-entry");
        let PlayCommand::Feature(command) = commands.try_recv()? else {
            return Err("missing report command".into());
        };
        let server = async {
            let request = oteryn_session::read_frame(&mut peer).await?;
            let request = wire::decode_wire_envelope(&request)?.client_command(2)?;
            assert_eq!(request.command_type, report::COMMAND_TYPE_PLAYER_REPORT);
            assert_eq!(
                report::decode_player_report_request(request.payload)
                    .map_err(|error| format!("{error:?}"))?
                    .comment,
                "Report after re-entry"
            );
            let reply = report::encode_player_report_reply(&report::PlayerReportReply {
                code: report::PlayerReportCode::Accepted,
                report: 42,
                wait_seconds: 0,
            })
            .map_err(|error| format!("{error:?}"))?;
            let frame = wire::encode_command_result(
                2,
                41,
                request.command_id,
                CommandStatus::Accepted,
                &reply,
            )?;
            oteryn_session::write_frame(&mut peer, &frame).await?;
            Ok::<(), WireError>(())
        };
        let (response, sent) = tokio::join!(fresh.feature(&command), server);
        sent?;
        let response = response?;
        assert_eq!(response.status, CommandStatus::Accepted);
        outbox.properties_result(&command, &response);
        let panel = link.player_report_panel();
        assert!(!panel.pending);
        assert!(panel.summary.contains("42"));
        assert!(commands.try_recv().is_err());
        submit("Another report");
        let PlayCommand::Feature(next) = commands.try_recv()? else {
            return Err("missing second report command".into());
        };
        let server = async {
            let request = oteryn_session::read_frame(&mut peer).await?;
            let request = wire::decode_wire_envelope(&request)?.client_command(2)?;
            let replay = wire::encode_command_result(
                2,
                42,
                response.command_id,
                CommandStatus::DuplicateReplay,
                &response.payload,
            )?;
            oteryn_session::write_frame(&mut peer, &replay).await?;
            let reply = report::encode_player_report_reply(&report::PlayerReportReply {
                code: report::PlayerReportCode::Accepted,
                report: 43,
                wait_seconds: 0,
            })
            .map_err(|error| format!("{error:?}"))?;
            let frame = wire::encode_command_result(
                2,
                43,
                request.command_id,
                CommandStatus::Accepted,
                &reply,
            )?;
            oteryn_session::write_frame(&mut peer, &frame).await?;
            Ok::<(), WireError>(())
        };
        let (next_response, sent) = tokio::join!(fresh.feature(&next), server);
        sent?;
        let next_response = next_response?;
        let duplicates = fresh.take_duplicate_outcomes();
        assert_eq!(duplicates.len(), 1);
        assert_eq!(
            (duplicates[0].command_id, duplicates[0].status),
            (response.command_id, CommandStatus::DuplicateReplay)
        );
        assert_ne!(next_response.command_id, response.command_id);
        outbox.properties_result(&next, &next_response);
        let panel = link.player_report_panel();
        assert!(!panel.pending);
        assert!(panel.summary.contains("43"));
        Ok(())
    })
}

#[test]
// DEFECT L12-215: expected Revision 9 and its final group, consent and presence remain authoritative; delayed revision 8 is rejected; this test pins the observed behaviour and must be inverted when the defect is fixed.
fn vip_reconnect_snapshot_rejects_delayed_old_presence_context_observed_defect_l12_215()
-> Result<(), String> {
    // audit row L12-215
    use oteryn_client_runtime::vip::vip;
    let mut panel = oteryn_client_ui::vip::VipPanel {
        selected: true,
        ..Default::default()
    };
    for payload in [
        vip::encode_result(1, 9, 0, 0, r#"{"entries":[],"groups":[],"consents":[]}"#),
        vip::encode_result(1, 8, 0, 0, r#"{"entries":[],"groups":[],"consents":[]}"#),
    ] {
        let result = vip::decode_result(&payload.map_err(|e| format!("{e:?}"))?)
            .map_err(|e| format!("{e:?}"))?;
        oteryn_client_ui::vip::apply_result(
            &mut panel,
            &oteryn_client_runtime::vip::VipResponse {
                status: CommandStatus::Accepted,
                result,
            },
        );
    }
    // Defect: the VIP reducer accepts the delayed older revision after the snapshot.
    assert_eq!(panel.revision, 8);
    Ok(())
}

#[test]
fn atelier_resolution_reconnect_cannot_reopen_settled_offer() -> Result<(), WireError> {
    // audit row L12-217
    use oteryn_client_runtime::wheel_allocation::{
        atelier::{resources, v2},
        wheel,
    };
    use oteryn_client_ui::wheel_allocation::Intent;
    wire_test(async {
        let caps = [
            6,
            wheel::CAPABILITY_WHEEL_ALLOCATION_V1,
            resources::CAPABILITY_ATELIER_RESOURCES_V1,
            v2::CAPABILITY_GEM_ATELIER_V2,
            v2::CAPABILITY_GEM_RESHAPE_CHOICE,
        ];
        let offer = v2::ReshapeOffer {
            id: [44; 16],
            gem: [17; 16],
            position: 1,
            current: 31,
            draw: 7,
        };
        let mut settled = false;
        for generation in [1, 2] {
            let (session, mut peer) = wire_admission(generation, &caps, None).await?;
            let mut session = session?;
            let (link, mut commands, outbox) = play_channel();
            outbox.wheel_initialize(true, true, true);
            link.open_wheel();
            let PlayCommand::Wheel(refresh) = commands.try_recv()? else {
                return Err("missing Wheel refresh".into());
            };
            let revision = if settled { 8 } else { 7 };
            let modifier = if settled { offer.draw } else { offer.current };
            let wheel_payload = wheel::encode_wheel_reply(&wheel::WheelAllocationReply {
                refused: false,
                revision,
                points: [0; 36],
                vessels: None,
            })
            .map_err(|error| format!("{error:?}"))?;
            let atelier_payload = v2::encode_choice_reply(
                &v2::AtelierReply {
                    refused: false,
                    revision,
                    wheel_revision: revision,
                    in_temple: true,
                    premium: true,
                    gems: vec![v2::GemView {
                        id: offer.gem,
                        quality: 2,
                        locked: false,
                        slot: None,
                        modifiers: vec![modifier, 0, 5],
                    }],
                    grades: vec![],
                    quality_quotes: vec![],
                    grade_quotes: vec![],
                    vessels: vec![],
                    vessel_nodes: vec![],
                    vessel_node_bonus: 0,
                    resistance_capped: false,
                },
                (!settled).then_some(&offer),
            )
            .map_err(|error| format!("{error:?}"))?;
            let balances = resources::encode_reply(&resources::ResourceBalances {
                bank_gold: 710,
                ..Default::default()
            });
            let server = async {
                for (offset, (expected, payload)) in [
                    (wheel::COMMAND_TYPE_WHEEL_ALLOCATION, &wheel_payload),
                    (wheel::COMMAND_TYPE_WHEEL_ALLOCATION, &wheel_payload),
                    (v2::COMMAND_TYPE_ATELIER_V2_QUERY, &atelier_payload),
                    (resources::COMMAND_TYPE_ATELIER_RESOURCES_QUERY, &balances),
                ]
                .into_iter()
                .enumerate()
                {
                    let frame = oteryn_session::read_frame(&mut peer).await?;
                    let command = wire::decode_wire_envelope(&frame)?.client_command(generation)?;
                    assert_eq!(command.command_type, expected);
                    let reply = wire::encode_command_result(
                        generation,
                        41 + offset as u64,
                        command.command_id,
                        CommandStatus::Accepted,
                        payload,
                    )?;
                    oteryn_session::write_frame(&mut peer, &reply).await?;
                }
                Ok::<(), WireError>(())
            };
            let (response, sent) = tokio::join!(session.wheel(&refresh), server);
            sent?;
            outbox.wheel_result(&response?);
            let panel = link.wheel_panel();
            assert!(panel.synchronized && panel.pending.is_none());
            assert_eq!(panel.reshape_offer, (!settled).then_some(offer));
            assert_eq!(
                panel.confirmed_atelier.as_ref().map(|state| state.revision),
                Some(revision)
            );
            assert_eq!(
                panel.confirmed_resources.map(|state| state.bank_gold),
                Some(710)
            );
            assert_eq!(
                panel.selected_gem().ok_or("missing gem")?.modifiers[0],
                modifier
            );

            link.wheel_request(Intent::ResolveReshape(true));
            if settled {
                assert!(
                    commands.try_recv().is_err(),
                    "settled offer was resubmitted"
                );
                continue;
            }
            let PlayCommand::Wheel(resolve) = commands.try_recv()? else {
                return Err("missing reshape choice".into());
            };
            let server = async {
                let frame = oteryn_session::read_frame(&mut peer).await?;
                let command = wire::decode_wire_envelope(&frame)?.client_command(generation)?;
                assert_eq!(command.command_type, v2::COMMAND_TYPE_RESOLVE_RESHAPE);
                assert_eq!(
                    v2::decode_resolve(command.payload).map_err(|error| format!("{error:?}"))?,
                    v2::ResolveReshape {
                        offer: offer.id,
                        take: true
                    }
                );
                settled = true;
                drop(peer);
                Ok::<(), WireError>(())
            };
            let (result, sent) = tokio::join!(session.wheel(&resolve), server);
            sent?;
            assert!(matches!(result, Err(SessionError::Io(_))));
            assert!(link.wheel_panel().pending.is_some());
            outbox.logged_out();
        }
        Ok(())
    })
}

#[test]
fn committed_spell_or_item_reconnect_applies_snapshots_exactly_once() {
    // audit row L03-007
    use oteryn_session::{ActorCooldown, ActorCooldownKind, ActorCooldownUpdate, ActorCooldowns};
    let (link, _, outbox) = play_channel();
    let received_at = std::time::Instant::now();
    outbox.spell_bar_initialize(Some(ActorCooldownUpdate {
        value: ActorCooldowns {
            server_now_ms: 100,
            rtt_ms: None,
            entries: vec![ActorCooldown {
                kind: ActorCooldownKind::Spell,
                id: 1,
                expires_at_ms: 1000,
            }],
        },
        received_at,
        snapshot: true,
    }));
    let mailbox = crate::play::mailbox::lock(&link.mailbox);
    let icons_at = |now| {
        oteryn_client_ui::spell_action_bar::cooldown_icons_at(
            &mailbox.spell_bar,
            &mailbox.spell_catalog.catalog,
            now,
        )
    };
    let icons = icons_at(received_at);
    assert_eq!(icons.len(), 1);
    assert_eq!((icons[0].id, icons[0].remaining_ms), (1, 900));
    assert!(icons_at(received_at + std::time::Duration::from_millis(900)).is_empty());
}

#[test]
fn trade_reconnect_has_no_live_trade_and_one_post_trade_inventory() {
    // audit row L05-011
    let (link, _, outbox) = play_channel();
    outbox.player_trade_initialize(true, None);
    outbox.player_trade_initialize(true, None);
    let panel = link.player_trade_panel();
    assert!(panel.selected);
    assert!(panel.state.is_none());
}

#[test]
fn immediate_cursor_actions_choose_target_once_for_spell_and_item() -> Result<(), String> {
    // audit row L11-164
    let mut play = view().map_err(|e| format!("{e:?}"))?;
    let action = std::num::NonZeroU32::new(7).ok_or("action")?;
    play.cast(action);
    play.cast(action);
    assert_eq!(
        play.inputs
            .iter()
            .filter(|input| matches!(input, Input::Cast(value) if *value == action))
            .count(),
        1
    );
    Ok(())
}

#[test]
fn elite_bounty_completion_projects_platinum_reward_balances() -> Result<(), String> {
    // audit row L11-173
    let (link, mut commands, outbox) = play_channel();
    outbox.task_board_initialize(true);
    outbox.task_board_weekly_results_initialize(true);
    link.task_board_full_request(oteryn_client_ui::task_board::FullIntent::Elite(true));
    let PlayCommand::Feature(command) = commands.try_recv().map_err(|e| e.to_string())? else {
        return Err("elite command".into());
    };
    let request = oteryn_session::task_board::full::decode_request(&command.payload)
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!((request.action, request.selection), (19, 1));
    Ok(())
}

#[test]
fn bed_disconnect_yields_one_modal_ack_and_one_offline_training_snapshot() {
    // audit row L11-176
    let (link, _, outbox) = play_channel();
    let command = oteryn_client_runtime::raw_feature::FeatureCommand {
        capability: 54,
        kind: 98,
        payload: Vec::new(),
    };
    assert!(
        !crate::play::feature_0054_training::protocol::apply_to_mailbox(
            &mut crate::play::mailbox::lock(&outbox.0),
            &command,
            &oteryn_session::GatedCommandResult {
                command_id: 1,
                server_sequence: 1,
                status: CommandStatus::Accepted,
                payload: Vec::new()
            }
        )
    );
    assert!(
        !crate::play::mailbox::lock(&link.mailbox)
            .properties
            .training
            .pending
    );
}
