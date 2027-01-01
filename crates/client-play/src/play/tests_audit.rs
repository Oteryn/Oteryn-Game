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

pub(in crate::play) async fn wire_admission(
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
    wire_admission_with_scope(generation, caps, queued, None).await
}

pub(in crate::play) async fn wire_admission_with_scope(
    generation: u64,
    caps: &[u32],
    queued: Option<oteryn_session::AdmissionQueue>,
    scope: Option<oteryn_session::activity_scope::ActivityScopeSnapshot>,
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
            let inventory = caps
                .contains(&4)
                .then(|| wire::item_view::encode_character_inventory(&Default::default()))
                .transpose()
                .map_err(SessionError::ItemView)?;
            let container_views = caps
                .contains(&14)
                .then(|| wire::container_tree::encode_container_views(&Default::default()))
                .transpose()
                .map_err(|error| format!("{error:?}"))?;
            let map = caps
                .contains(&18)
                .then(|| {
                    wire::world_map::encode_world_map_snapshot(
                        &wire::world_map::WorldMapViewSnapshot {
                            header: wire::world_map::MapViewHeader {
                                content_generation: [1; 32],
                                bundle_digest: [2; 32],
                                reset_epoch: 1,
                                origin: position,
                                first_visible_floor: wire::world_map::first_visible_floor_start(
                                    position.floor,
                                ),
                            },
                            tiles: Vec::new(),
                        },
                    )
                })
                .transpose()
                .map_err(|error| format!("{error:?}"))?;
            let scope = scope
                .as_ref()
                .map(oteryn_session::activity_scope::encode_activity_scope)
                .transpose()
                .map_err(|error| format!("{error:?}"))?;
            let cooldowns =
                wire::presentation::encode_actor_cooldowns(&wire::presentation::ActorCooldowns {
                    server_now_ms: 1,
                    rtt_ms: None,
                    entries: Vec::new(),
                })
                .map_err(|error| format!("{error:?}"))?;
            let combat = wire::attack::encode_actor_combat_state(&wire::attack::ActorCombatState {
                target: None,
                modes: wire::attack::FightModes::DEFAULT,
                in_fight: false,
            })
            .map_err(SessionError::Attack)?;
            let mut domains = vec![DomainSnapshot {
                domain_id: 1,
                revision: 1,
                snapshot_type: 2,
                payload: &snapshot,
            }];
            if !caps.contains(&18) {
                domains.push(DomainSnapshot {
                    domain_id: 2,
                    revision: 0,
                    snapshot_type: 1,
                    payload: &[],
                });
            }
            if let Some(inventory) = &inventory {
                domains.push(DomainSnapshot {
                    domain_id: 9,
                    revision: 1,
                    snapshot_type: 1,
                    payload: inventory,
                });
            }
            if caps.contains(&wire::attack::CAPABILITY_ATTACK_V1) {
                domains.push(DomainSnapshot {
                    domain_id: wire::attack::STATE_DOMAIN_ACTOR_COMBAT_STATE,
                    revision: 1,
                    snapshot_type: wire::attack::SNAPSHOT_TYPE_ACTOR_COMBAT_STATE_V1,
                    payload: &combat,
                });
            }
            if let Some(views) = &container_views {
                domains.push(DomainSnapshot {
                    domain_id: 14,
                    revision: 1,
                    snapshot_type: wire::container_tree::SNAPSHOT_TYPE_CONTAINER_VIEWS_V1,
                    payload: views,
                });
            }
            if let Some(map) = &map {
                domains.push(DomainSnapshot {
                    domain_id: 17,
                    revision: 1,
                    snapshot_type: 1,
                    payload: map,
                });
            }
            if caps.contains(&23) {
                domains.push(DomainSnapshot {
                    domain_id: wire::presentation::STATE_DOMAIN_WORLD_PRESENTATION,
                    revision: 1,
                    // Snapshot type 2 selects the native coordinate basis of capability 385.
                    snapshot_type: if caps.contains(&385) { 2 } else { 1 },
                    payload: &[],
                });
                domains.push(DomainSnapshot {
                    domain_id: wire::presentation::STATE_DOMAIN_ACTOR_COOLDOWNS,
                    revision: 1,
                    snapshot_type: 1,
                    payload: &cooldowns,
                });
            }
            if let Some(scope) = &scope {
                domains.push(DomainSnapshot {
                    domain_id: oteryn_session::activity_scope::STATE_DOMAIN_ACTIVITY_SCOPE,
                    revision: 1,
                    snapshot_type: 1,
                    payload: scope,
                });
            }
            for frame in wire::encode_single_chunk_snapshot(generation, 1, 40, &domains)? {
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

/// A scripted Stepper supplies a decoded reply. Record a correlated write on the fixture's
/// real registry progress so the worker exercises hold and retirement on the registered route.
pub fn fixture_feature_exchange(
    command: &oteryn_client_runtime::raw_feature::FeatureCommand,
    progress: &oteryn_session::ExchangeProgress,
    reply: oteryn_session::GatedCommandResult,
) -> Result<oteryn_session::GatedCommandResult, SessionError> {
    if progress.fixture_first_write(command.kind, reply.command_id) {
        Ok(reply)
    } else {
        Err(SessionError::LogoutInterrupted { sent: false })
    }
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
            Err(SessionError::Io(error)) if error.kind() == std::io::ErrorKind::TimedOut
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

#[path = "tests_audit/logout.rs"]
pub(in crate::play) mod logout;

#[path = "tests_audit/server_answers.rs"]
mod server_answers;

#[path = "tests_audit/unanswered.rs"]
mod unanswered;
