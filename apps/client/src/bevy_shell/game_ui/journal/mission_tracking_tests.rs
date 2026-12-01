use super::*;
use crate::play::run_session;
use oteryn_protocol_oteryn::{
    ChannelId, DomainSnapshot, GameSessionId, ServerAcceptedValue, WorldId, decode_wire_envelope,
    encode_command_result, encode_liveness_probe, encode_server_accepted,
    encode_single_chunk_snapshot, encode_state_delta, world_object,
    world_spatial::{self, ActorPosition, WorldSpatialObservation},
};
use oteryn_session::{Admission, CharacterId, CommandStatus, Session, read_frame, write_frame};
use quest_log::{
    CAPABILITY_QUEST_LOG_V1, CAPABILITY_QUEST_MISSION_TRACK_CAP_REFUSAL_V1,
    CAPABILITY_QUEST_MISSION_TRACKING_V1, MAX_FREE_TRACKED_MISSIONS, MAX_PREMIUM_TRACKED_MISSIONS,
    QuestLine, QuestListEntry, QuestLog, QuestLogQuery, QuestLogView, QuestMission,
    QuestMissionTrackRefusal, QuestRefusal, TrackedMission, decode_quest_log_query,
    decode_quest_mission_track, encode_quest_log, encode_quest_log_missions,
};
use std::time::Duration;
use tokio::io::DuplexStream;

#[path = "mission_tracking_tests/runtime_exchange.rs"]
mod runtime_exchange;

type Error = Box<dyn std::error::Error>;
const DEADLINE: Duration = Duration::from_secs(5);

fn id(marker: u8) -> [u8; 16] {
    let mut bytes = [marker; 16];
    bytes[6] = 0x70;
    bytes[8] = 0x80;
    bytes
}

async fn admit(
    client: DuplexStream,
    server: &mut DuplexStream,
    caps: &[u32],
    payload: &[u8],
) -> Result<Session<DuplexStream>, Error> {
    let peer = async {
        let _ = read_frame(server).await?;
        write_frame(
            server,
            &encode_server_accepted(&ServerAcceptedValue {
                game_session_id: GameSessionId::decode(&id(2))?,
                world_id: WorldId::decode(&id(3))?,
                channel_id: ChannelId::decode(&id(4))?,
                connection_generation: 1,
                current_server_sequence: 0,
                next_command_id: 1,
                schema_revision: 1,
                selected_capabilities: caps,
            })?,
        )
        .await?;
        let spatial = world_spatial::encode_world_spatial(&WorldSpatialObservation {
            content_generation: [1; 32],
            actor_position: ActorPosition {
                x: 100,
                y: 100,
                floor: 7,
            },
        });
        let overlay = world_object::encode_world_object_overlay_snapshot(&[])
            .map_err(|_| "overlay encode")?;
        for frame in encode_single_chunk_snapshot(
            1,
            1,
            0,
            &[
                DomainSnapshot {
                    domain_id: world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
                    revision: 0,
                    snapshot_type: world_spatial::SNAPSHOT_TYPE_WORLD_SPATIAL_V1,
                    payload: &spatial,
                },
                DomainSnapshot {
                    domain_id: world_object::STATE_DOMAIN_WORLD_OBJECT_OVERLAY,
                    revision: 0,
                    snapshot_type: world_object::SNAPSHOT_TYPE_WORLD_OBJECT_OVERLAY_V1,
                    payload: &overlay,
                },
                DomainSnapshot {
                    domain_id: 16,
                    revision: 0,
                    snapshot_type: 1,
                    payload,
                },
            ],
        )? {
            write_frame(server, &frame).await?;
        }
        Ok::<_, Error>(())
    };
    let (admitted, sent) = tokio::join!(
        Session::admit(
            client,
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: CharacterId::decode(&id(1))?,
                admission_material: b"quest-tracker",
                client_build_id: "quest-tracker-test",
                supported_capabilities: caps,
                deadline: DEADLINE,
            },
        ),
        peer,
    );
    sent?;
    Ok(admitted?)
}

fn panel(host: &HostOwner) -> Result<quest_log::QuestPanel, Error> {
    Ok(host.play.as_ref().ok_or("play")?.link.quest_panel())
}

async fn wait_for(
    host: &HostOwner,
    ready: impl Fn(&quest_log::QuestPanel) -> bool,
) -> Result<(), Error> {
    while !ready(&panel(host)?) {
        tokio::task::yield_now().await;
    }
    Ok(())
}

fn run_case(case: impl AsyncFnOnce() -> Result<(), Error> + Send + 'static) -> Result<(), Error> {
    let thread = std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|error| error.to_string())?;
            runtime
                .block_on(async { tokio::time::timeout(DEADLINE, case()).await })
                .map_err(|error| error.to_string())?
                .map_err(|error| error.to_string())
        })?;
    match thread.join() {
        Ok(result) => result.map_err(Into::into),
        Err(payload) => std::panic::resume_unwind(payload),
    }
}

#[test]
fn gap_0577_quest_mission_tracking() -> Result<(), Error> {
    run_case(async || {
        let (mut host, commands, outbox) = super::super::tests::host()?;
        let (client, mut server) = tokio::io::duplex(4096);
        let line = QuestLine {
            quest_index: 73,
            completed: false,
            missions: (1..=3)
                .map(|mission_index| QuestMission {
                    mission_index,
                    name: format!("Mission {mission_index}"),
                    text: format!("Objective {mission_index}"),
                    done: false,
                })
                .collect(),
        };
        let confirmed = |mission: usize| QuestLine {
            missions: vec![line.missions[mission].clone()],
            ..line.clone()
        };
        let mut log = QuestLog {
            view: Some(QuestLogView::Line(line.clone())),
            tracked: vec![confirmed(0)],
            ..default()
        };
        log.tracked
            .extend((1..MAX_FREE_TRACKED_MISSIONS - 1).map(|index| QuestLine {
                quest_index: index as u32,
                ..confirmed(0)
            }));
        let caps = [
            CAPABILITY_QUEST_LOG_V1,
            CAPABILITY_QUEST_MISSION_TRACKING_V1,
            CAPABILITY_QUEST_MISSION_TRACK_CAP_REFUSAL_V1,
        ];
        let snapshot = encode_quest_log_missions(&log).map_err(|_| "snapshot encode")?;
        let session = admit(client, &mut server, &caps, &snapshot).await?;
        let task = tokio::spawn(run_session(session, commands, outbox));
        wait_for(&host, |panel| panel.state.revision == Some(0)).await?;
        host.play.as_ref().ok_or("play")?.link.quest_set_open(true);
        let key = Key {
            generation: host.generation(),
            tab: Tab::Quests,
        };
        let mut state = State {
            key: Some(key),
            displayed_quest: Some(73),
            ..default()
        };
        let values = Values::default();
        for kind in [Kind::Mission(73, 2), Kind::Track] {
            state.displayed_mission = Some(2);
            assert!(perform(
                &mut host,
                &mut state,
                Action { key, kind },
                &values
            ));
        }
        let frame = read_frame(&mut server).await?;
        let command = decode_wire_envelope(&frame)?.client_command(1)?;
        assert_eq!(command.command_type, 6318);
        let requested =
            decode_quest_mission_track(command.payload).map_err(|_| "decode mission tracking")?;
        assert_eq!(requested.len(), MAX_FREE_TRACKED_MISSIONS);
        assert_eq!(
            requested[0],
            TrackedMission {
                quest_index: 73,
                mission_index: 1
            }
        );
        assert_eq!(
            requested[requested.len() - 1],
            TrackedMission {
                quest_index: 73,
                mission_index: 2
            }
        );
        assert_eq!(panel(&host)?.state.log.tracked, log.tracked);
        write_frame(
            &mut server,
            &encode_command_result(1, 1, command.command_id, CommandStatus::Accepted, &[])?,
        )
        .await?;
        // The idle probe is serviced after the command result has reached the mailbox.
        write_frame(&mut server, &encode_liveness_probe(1, 1)?).await?;
        let ack = read_frame(&mut server).await?;
        assert_eq!(decode_wire_envelope(&ack)?.liveness_ack(1)?.probe_id, 1);
        assert_eq!(panel(&host)?.state.log.tracked, log.tracked);
        assert!(
            model::quests(&panel(&host)?, 0, false)
                .status
                .contains("Waiting for server confirmation")
        );
        log.tracked.push(confirmed(1));
        let delta = encode_quest_log_missions(&log).map_err(|_| "delta encode")?;
        write_frame(&mut server, &encode_state_delta(1, 2, 16, 0, 1, 1, &delta)?).await?;
        wait_for(&host, |panel| panel.state.revision == Some(1)).await?;
        let confirmed_panel = panel(&host)?;
        assert_eq!(confirmed_panel.state.log.tracked, log.tracked);
        let view = model::quests(&confirmed_panel, 0, false);
        assert!(view.tracker.contains("Mission 1: Objective 1"));
        assert!(view.tracker.contains("Mission 2: Objective 2"));
        assert_eq!(
            view.missions
                .iter()
                .filter(|row| row.label.ends_with("(tracked)"))
                .count(),
            2
        );
        assert!(view.tracker.contains(&format!(
            "{MAX_FREE_TRACKED_MISSIONS} Free / {MAX_PREMIUM_TRACKED_MISSIONS} Premium"
        )));

        for kind in [Kind::Mission(73, 3), Kind::Track] {
            state.displayed_mission = Some(3);
            assert!(perform(
                &mut host,
                &mut state,
                Action { key, kind },
                &values
            ));
        }
        let frame = read_frame(&mut server).await?;
        let command = decode_wire_envelope(&frame)?.client_command(1)?;
        assert_eq!(command.command_type, 6318);
        assert_eq!(
            decode_quest_mission_track(command.payload)
                .map_err(|_| "decode over-limit request")?
                .len(),
            MAX_FREE_TRACKED_MISSIONS + 1
        );
        // Both commands receive quest progress already on the wire before their refusal.
        let cap = MAX_FREE_TRACKED_MISSIONS as u32;
        for (sequence, response, expected) in [
            (
                3,
                QuestMissionTrackRefusal::TrackingCapReached { cap }.encode(),
                QuestRefusal::TrackingCapReached { cap },
            ),
            (5, Vec::new(), QuestRefusal::Rejected),
        ] {
            let command_id = if sequence == 3 {
                command.command_id
            } else {
                assert!(perform(
                    &mut host,
                    &mut state,
                    Action {
                        key,
                        kind: Kind::Track
                    },
                    &values
                ));
                let frame = read_frame(&mut server).await?;
                decode_wire_envelope(&frame)?.client_command(1)?.command_id
            };
            let revision = sequence / 2;
            log.tracked[0].missions[0].text = format!("Progress {revision}");
            let delta = encode_quest_log_missions(&log).map_err(|_| "progress encode")?;
            write_frame(
                &mut server,
                &encode_state_delta(1, sequence, 16, revision, revision + 1, 1, &delta)?,
            )
            .await?;
            write_frame(
                &mut server,
                &encode_command_result(
                    1,
                    sequence + 1,
                    command_id,
                    CommandStatus::Rejected,
                    &response,
                )?,
            )
            .await?;
            write_frame(&mut server, &encode_liveness_probe(1, sequence)?).await?;
            let ack = read_frame(&mut server).await?;
            assert_eq!(
                decode_wire_envelope(&ack)?.liveness_ack(1)?.probe_id,
                sequence
            );
            wait_for(&host, |panel| panel.state.revision == Some(revision + 1)).await?;
            let confirmed_panel = panel(&host)?;
            assert_eq!(confirmed_panel.state.revision, Some(revision + 1));
            assert_eq!(confirmed_panel.state.log.tracked, log.tracked);
            assert_eq!(confirmed_panel.state.refusal, Some(expected));
            let status = if sequence == 3 {
                "Tracking limit reached"
            } else {
                "Quest request refused"
            };
            assert!(
                model::quests(&confirmed_panel, 0, false)
                    .status
                    .contains(status)
            );
            assert!(quest_log::mission_tracking_status(&confirmed_panel).contains(status));
        }

        assert!(perform(
            &mut host,
            &mut state,
            Action {
                key,
                kind: Kind::ClearTracker
            },
            &values
        ));
        let frame = read_frame(&mut server).await?;
        let command = decode_wire_envelope(&frame)?.client_command(1)?;
        assert_eq!(command.command_type, 6318);
        assert!(command.payload.is_empty());
        write_frame(
            &mut server,
            &encode_command_result(1, 7, command.command_id, CommandStatus::Accepted, &[])?,
        )
        .await?;
        log.tracked.clear();
        let delta = encode_quest_log_missions(&log).map_err(|_| "clear delta encode")?;
        write_frame(&mut server, &encode_state_delta(1, 8, 16, 3, 4, 1, &delta)?).await?;
        wait_for(&host, |panel| panel.state.revision == Some(4)).await?;
        assert!(panel(&host)?.state.log.tracked.is_empty());
        drop(host);
        task.await?;
        Ok(())
    })
}

#[test]
fn gap_0577_legacy_quest_tracking_keeps_command_22_bytes() -> Result<(), Error> {
    run_case(async || {
        let (mut host, commands, outbox) = super::super::tests::host()?;
        let (client, mut server) = tokio::io::duplex(4096);
        let log = super::super::tests::quest_state().log;
        let snapshot = encode_quest_log(&log).map_err(|_| "legacy snapshot encode")?;
        let session = admit(client, &mut server, &[CAPABILITY_QUEST_LOG_V1], &snapshot).await?;
        let task = tokio::spawn(run_session(session, commands, outbox));
        wait_for(&host, |panel| panel.state.revision == Some(0)).await?;
        host.play.as_ref().ok_or("play")?.link.quest_set_open(true);
        let key = Key {
            generation: host.generation(),
            tab: Tab::Quests,
        };
        let mut state = State {
            key: Some(key),
            displayed_quest: Some(73),
            ..default()
        };
        assert!(perform(
            &mut host,
            &mut state,
            Action {
                key,
                kind: Kind::Track
            },
            &Values::default()
        ));
        let frame = read_frame(&mut server).await?;
        let command = decode_wire_envelope(&frame)?.client_command(1)?;
        assert_eq!(command.command_type, 22);
        assert_eq!(command.payload, &[0x1a, 0x02, 0x08, 73]);
        write_frame(
            &mut server,
            &encode_command_result(1, 1, command.command_id, CommandStatus::Accepted, &[])?,
        )
        .await?;
        drop(host);
        task.await?;
        Ok(())
    })
}

fn click_automation(app: &mut App, label: &str) -> Result<(), Error> {
    let world = app.world_mut();
    let mut buttons = world.query_filtered::<(Entity, &Children), With<tracker::ButtonAction>>();
    let entity = buttons
        .iter(world)
        .find_map(|(entity, children)| {
            children
                .iter()
                .any(|child| world.get::<Text>(child).is_some_and(|text| text.0 == label))
                .then_some(entity)
        })
        .ok_or_else(|| format!("missing {label} control"))?;
    world.trigger(Activate { entity });
    Ok(())
}

#[test]
fn native_tracker_automates_missions_through_the_session() -> Result<(), Error> {
    native_tracker_case(DiscoveryReply::Lookup)
}

#[test]
fn native_tracker_falls_back_on_legacy_peer_without_changing_selection() -> Result<(), Error> {
    native_tracker_case(DiscoveryReply::LegacyPeer {
        list_view: false,
        refusal: None,
    })
}

#[test]
fn native_tracker_restores_legacy_peer_list_before_tracking() -> Result<(), Error> {
    native_tracker_case(DiscoveryReply::LegacyPeer {
        list_view: true,
        refusal: None,
    })
}

#[test]
fn native_tracker_retries_legacy_detail_after_rate_refusal() -> Result<(), Error> {
    native_tracker_case(DiscoveryReply::LegacyPeer {
        list_view: false,
        refusal: Some(LegacyRefusal::Detail),
    })
}

#[test]
fn native_tracker_retries_foreground_restore_after_rate_refusal() -> Result<(), Error> {
    native_tracker_case(DiscoveryReply::LegacyPeer {
        list_view: true,
        refusal: Some(LegacyRefusal::Restore),
    })
}

#[test]
fn native_tracker_restores_listed_quest_after_two_saturated_windows() -> Result<(), Error> {
    native_tracker_case(DiscoveryReply::LegacyPeer {
        list_view: false,
        refusal: Some(LegacyRefusal::RestoreTwice),
    })
}

#[test]
fn native_tracker_resumes_after_permanently_rejected_foreground_restore() -> Result<(), Error> {
    native_tracker_case(DiscoveryReply::LegacyPeer {
        list_view: false,
        refusal: Some(LegacyRefusal::RestoreUnavailable),
    })
}

#[test]
fn native_tracker_rechecks_mission_progress_before_replacement() -> Result<(), Error> {
    native_tracker_case(DiscoveryReply::NewerLine)
}

#[test]
fn native_tracker_uses_lookup_newer_than_buffered_progress() -> Result<(), Error> {
    native_tracker_case(DiscoveryReply::NewerLookup)
}

#[test]
fn native_tracker_uses_empty_lookup_newer_than_buffered_progress() -> Result<(), Error> {
    native_tracker_case(DiscoveryReply::EmptyLookup)
}

#[derive(Clone, Copy)]
enum DiscoveryReply {
    Lookup,
    LegacyPeer {
        list_view: bool,
        refusal: Option<LegacyRefusal>,
    },
    NewerLine,
    NewerLookup,
    EmptyLookup,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum LegacyRefusal {
    Detail,
    Restore,
    RestoreTwice,
    RestoreUnavailable,
}

fn native_tracker_case(reply: DiscoveryReply) -> Result<(), Error> {
    run_case(async move || {
        let (host, commands, outbox) = super::super::tests::host()?;
        let (client, mut server) = tokio::io::duplex(4096);
        let mut log = super::super::tests::quest_state().log;
        let Some(QuestLogView::Line(discovered)) = log.view.take() else {
            return Err("discovered line".into());
        };
        let legacy = matches!(reply, DiscoveryReply::LegacyPeer { .. });
        let tracked_count = if legacy {
            MAX_FREE_TRACKED_MISSIONS - 1
        } else {
            MAX_FREE_TRACKED_MISSIONS
        };
        log.tracked = (1..=tracked_count)
            .map(|index| QuestLine {
                quest_index: index as u32,
                ..discovered.clone()
            })
            .collect();
        let list_view = matches!(
            reply,
            DiscoveryReply::LegacyPeer {
                list_view: true,
                ..
            }
        );
        log.view = if list_view {
            Some(QuestLogView::List(vec![QuestListEntry {
                quest_index: discovered.quest_index,
                completed: false,
            }]))
        } else {
            Some(QuestLogView::Line(log.tracked[0].clone()))
        };
        let mut caps = vec![
            CAPABILITY_QUEST_LOG_V1,
            CAPABILITY_QUEST_MISSION_TRACKING_V1,
        ];
        if !legacy {
            caps.push(CAPABILITY_QUEST_MISSION_TRACK_CAP_REFUSAL_V1);
        }
        let snapshot = encode_quest_log_missions(&log).map_err(|_| "snapshot encode")?;
        let session = admit(client, &mut server, &caps, &snapshot).await?;
        let task = tokio::spawn(run_session(session, commands, outbox));
        wait_for(&host, |panel| panel.state.revision == Some(0)).await?;
        let link = &host.play.as_ref().ok_or("play")?.link;
        link.open_quest_tracker();
        link.quest_set_open(true);
        if list_view {
            link.quest_open_tracked_mission(1, 1);
        }
        assert!(link.quest_select_mission(1, 1));

        let mut app = App::new();
        app.add_plugins((MinimalPlugins, bevy::asset::AssetPlugin::default()))
            .init_asset::<Image>()
            .init_asset::<Font>()
            .insert_non_send(host)
            .add_systems(Startup, crate::bevy_shell::ui::setup);
        tracker::install(&mut app);
        app.update();
        click_automation(&mut app, "Auto-track new quests: Off")?;
        click_automation(&mut app, "Auto-untrack completed missions: Off")?;

        // Opening the tracker requests the discovery baseline. Its next poll adds quest 73.
        for (sequence, list) in [
            (1, Vec::new()),
            (
                2,
                vec![QuestListEntry {
                    quest_index: discovered.quest_index,
                    completed: false,
                }],
            ),
        ] {
            let frame = read_frame(&mut server).await?;
            let command = decode_wire_envelope(&frame)?.client_command(1)?;
            assert_eq!(command.command_type, 22);
            assert_eq!(
                decode_quest_log_query(command.payload),
                Ok(QuestLogQuery::ListOnly)
            );
            let payload = encode_quest_log(&QuestLog {
                view: Some(QuestLogView::List(list.clone())),
                ..default()
            })
            .map_err(|_| "discovery list encode")?;
            write_frame(
                &mut server,
                &encode_command_result(
                    1,
                    sequence,
                    command.command_id,
                    CommandStatus::Accepted,
                    &payload,
                )?,
            )
            .await?;
            wait_for(app.world().non_send::<HostOwner>(), |panel| {
                panel.tracker.observed_list()
                    && panel.state.list == list
                    && !panel.tracking_pending()
            })
            .await?;
            app.update();
        }
        let frame = read_frame(&mut server).await?;
        let command = decode_wire_envelope(&frame)?.client_command(1)?;
        assert_eq!(command.command_type, 22);
        assert_eq!(command.payload, &[0x2a, 0x02, 0x08, 73]);
        let mut new_pair = TrackedMission {
            quest_index: discovered.quest_index,
            mission_index: discovered.missions[0].mission_index,
        };
        let owner = app.world().non_send::<HostOwner>();
        let link = &owner.play.as_ref().ok_or("play")?.link;
        let mut sequence = 3;
        let mut revision = 0;
        let mut tick_at = std::time::Instant::now() + Duration::from_secs(1);
        let command_id = command.command_id;
        if let DiscoveryReply::LegacyPeer { refusal, .. } = reply {
            link.quest_open_tracked_mission(1, 1);
            assert_eq!(panel(owner)?.tracker_selection, Some(1));
            // The older peer offers 577 but rejects the lookup's command-22 field.
            write_frame(
                &mut server,
                &encode_command_result(1, sequence, command_id, CommandStatus::Rejected, &[])?,
            )
            .await?;
            wait_for(owner, |panel| !panel.tracking_pending()).await?;

            let mut peer_log = log.clone();
            let mut retired_view = None;
            let mut journal = quest_log::QuestPanel::default();
            let fallback = QuestLogQuery::Quest {
                quest_index: discovered.quest_index,
            };
            let restore = if list_view {
                QuestLogQuery::List
            } else {
                QuestLogQuery::Quest { quest_index: 1 }
            };
            for (query, kind) in [
                (fallback.clone(), LegacyRefusal::Detail),
                (restore, LegacyRefusal::Restore),
            ] {
                let refusals = match (kind, refusal) {
                    (
                        LegacyRefusal::Restore,
                        Some(LegacyRefusal::RestoreTwice | LegacyRefusal::RestoreUnavailable),
                    ) => 2,
                    (kind, Some(refused)) if kind == refused => 1,
                    _ => 0,
                };
                let quest_list = || {
                    let mut list = vec![QuestListEntry {
                        quest_index: discovered.quest_index,
                        completed: false,
                    }];
                    if refusal == Some(LegacyRefusal::RestoreTwice) {
                        list.insert(
                            0,
                            QuestListEntry {
                                quest_index: 1,
                                completed: false,
                            },
                        );
                    }
                    list
                };
                for _ in 0..refusals {
                    // Refresh shares the command-22 window with both background requests.
                    let refreshes = if refusal == Some(LegacyRefusal::RestoreUnavailable) {
                        0
                    } else {
                        2
                    };
                    for _ in 0..refreshes {
                        link.quest_request(&QuestLogQuery::ListOnly);
                        let frame = read_frame(&mut server).await?;
                        let refresh = decode_wire_envelope(&frame)?.client_command(1)?;
                        assert_eq!(refresh.command_type, 22);
                        assert_eq!(
                            decode_quest_log_query(refresh.payload),
                            Ok(QuestLogQuery::ListOnly)
                        );
                        let payload = encode_quest_log(&QuestLog {
                            view: Some(QuestLogView::List(quest_list())),
                            ..default()
                        })
                        .map_err(|_| "refresh encode")?;
                        sequence += 1;
                        write_frame(
                            &mut server,
                            &encode_command_result(
                                1,
                                sequence,
                                refresh.command_id,
                                CommandStatus::Accepted,
                                &payload,
                            )?,
                        )
                        .await?;
                        wait_for(owner, |panel| !panel.tracking_pending()).await?;
                    }
                    link.quest_tracker_tick(tick_at);
                    let frame = read_frame(&mut server).await?;
                    let refused = decode_wire_envelope(&frame)?.client_command(1)?;
                    assert_eq!(refused.command_type, 22);
                    assert_eq!(decode_quest_log_query(refused.payload), Ok(query.clone()));
                    sequence += 1;
                    write_frame(
                        &mut server,
                        &encode_command_result(
                            1,
                            sequence,
                            refused.command_id,
                            CommandStatus::Rejected,
                            &[],
                        )?,
                    )
                    .await?;
                    wait_for(owner, |panel| !panel.tracking_pending()).await?;

                    link.quest_tracker_tick(std::time::Instant::now());
                    assert!(
                        !panel(owner)?.tracking_pending(),
                        "wait for command-22 capacity"
                    );
                    tick_at = tick_at.max(std::time::Instant::now()) + Duration::from_secs(1);
                }
                if refusals == 2 {
                    link.quest_tracker_tick(tick_at);
                    assert!(
                        panel(owner)?.tracking_pending(),
                        "verify listing after repeated refusal"
                    );
                    let frame = read_frame(&mut server).await?;
                    let verify = decode_wire_envelope(&frame)?.client_command(1)?;
                    assert_eq!(verify.command_type, 22);
                    assert_eq!(
                        decode_quest_log_query(verify.payload),
                        Ok(QuestLogQuery::ListOnly)
                    );
                    let payload = encode_quest_log(&QuestLog {
                        view: Some(QuestLogView::List(quest_list())),
                        ..default()
                    })
                    .map_err(|_| "verify list encode")?;
                    sequence += 1;
                    write_frame(
                        &mut server,
                        &encode_command_result(
                            1,
                            sequence,
                            verify.command_id,
                            CommandStatus::Accepted,
                            &payload,
                        )?,
                    )
                    .await?;
                    wait_for(owner, |panel| !panel.tracking_pending()).await?;
                    tick_at = tick_at.max(std::time::Instant::now()) + Duration::from_secs(1);
                    if refusal == Some(LegacyRefusal::RestoreUnavailable) {
                        retired_view = Some(QuestLogView::List(quest_list()));
                        link.update_quest_snapshot(&mut journal);
                        assert_eq!(journal.state.log.view, retired_view);
                        assert_eq!(journal.state.list, quest_list());
                        assert!(journal.journal_line().is_none());
                        assert_eq!(journal.tracker_selection, None);
                        assert_eq!(journal.mission, None);
                        break;
                    }
                }
                link.quest_tracker_tick(tick_at);
                assert!(
                    panel(owner)?.tracking_pending(),
                    "retry {query:?} after the window drains"
                );
                let frame = read_frame(&mut server).await?;
                let detail = decode_wire_envelope(&frame)?.client_command(1)?;
                assert_eq!(detail.command_type, 22);
                assert_eq!(decode_quest_log_query(detail.payload), Ok(query.clone()));
                sequence += 1;
                write_frame(
                    &mut server,
                    &encode_command_result(
                        1,
                        sequence,
                        detail.command_id,
                        CommandStatus::Accepted,
                        &[],
                    )?,
                )
                .await?;
                sequence += 1;
                peer_log.view = if query == fallback {
                    Some(QuestLogView::Line(discovered.clone()))
                } else {
                    log.view.clone()
                };
                let delta = encode_quest_log_missions(&peer_log)
                    .map_err(|_| "legacy quest detail encode")?;
                write_frame(
                    &mut server,
                    &encode_state_delta(1, sequence, 16, revision, revision + 1, 1, &delta)?,
                )
                .await?;
                revision += 1;
                wait_for(owner, |panel| {
                    panel.state.revision == Some(revision) && !panel.tracking_pending()
                })
                .await?;
                // The tracker panel projects the selected tracked line over the journal view.
                link.update_quest_snapshot(&mut journal);
                assert_eq!(journal.state.log.view, log.view);
                assert_eq!(panel(owner)?.tracker_selection, Some(1));
                assert_eq!(panel(owner)?.mission, Some(1));
                tick_at = tick_at.max(std::time::Instant::now()) + Duration::from_secs(1);
            }

            if refusal == Some(LegacyRefusal::RestoreTwice) {
                let Some(QuestLogView::Line(line)) = &mut peer_log.view else {
                    return Err("restored foreground line".into());
                };
                line.missions[0].done = true;
                let delta = encode_quest_log_missions(&peer_log)
                    .map_err(|_| "foreground progress encode")?;
                write_frame(
                    &mut server,
                    &encode_state_delta(1, sequence + 1, 16, revision, revision + 1, 1, &delta)?,
                )
                .await?;
                wait_for(owner, |panel| panel.state.revision == Some(revision + 1)).await?;
                link.update_quest_snapshot(&mut journal);
                assert_eq!(journal.state.log.view, peer_log.view);
                drop(app);
                task.await?;
                return Ok(());
            }
            if refusal == Some(LegacyRefusal::Restore) {
                // Refresh invalidates the discovery candidate. The restored
                // projection is independent of the next discovery lookup.
                drop(app);
                task.await?;
                return Ok(());
            }
            link.quest_tracker_tick(tick_at);
            let frame = read_frame(&mut server).await?;
            let replacement = decode_wire_envelope(&frame)?.client_command(1)?;
            assert_eq!(replacement.command_type, 6318);
            let requested = decode_quest_mission_track(replacement.payload)
                .map_err(|_| "legacy automation request")?;
            assert_eq!(requested.len(), MAX_FREE_TRACKED_MISSIONS);
            assert_eq!(requested.last(), Some(&new_pair));
            write_frame(
                &mut server,
                &encode_command_result(
                    1,
                    sequence + 1,
                    replacement.command_id,
                    CommandStatus::Accepted,
                    &[],
                )?,
            )
            .await?;
            peer_log.tracked.push(discovered);
            let delta =
                encode_quest_log_missions(&peer_log).map_err(|_| "legacy tracking encode")?;
            write_frame(
                &mut server,
                &encode_state_delta(1, sequence + 2, 16, revision, revision + 1, 1, &delta)?,
            )
            .await?;
            wait_for(owner, |panel| panel.state.revision == Some(revision + 1)).await?;
            link.update_quest_snapshot(&mut journal);
            if retired_view.is_some() {
                // The legacy peer keeps publishing its discovery detail.
                assert_eq!(journal.state.log.view, retired_view);
                assert!(journal.journal_line().is_none());
                assert_eq!(journal.tracker_selection, None);
                assert_eq!(journal.mission, None);
            } else {
                assert_eq!(journal.state.log.view, peer_log.view);
                assert_eq!(journal.tracker_selection, Some(1));
                assert_eq!(journal.mission, Some(1));
            }
            assert_eq!(journal.state.log.tracked, peer_log.tracked);
            drop(app);
            task.await?;
            return Ok(());
        }
        if matches!(
            reply,
            DiscoveryReply::NewerLookup | DiscoveryReply::EmptyLookup
        ) {
            // Already in flight when the lookup reads the subsequently advanced copy.
            log.view = Some(QuestLogView::Line(discovered.clone()));
            revision += 1;
            let delta = encode_quest_log_missions(&log).map_err(|_| "buffered line encode")?;
            write_frame(
                &mut server,
                &encode_state_delta(1, sequence, 16, 0, revision, 1, &delta)?,
            )
            .await?;
            sequence += 1;
        }
        if matches!(reply, DiscoveryReply::NewerLookup) {
            new_pair.mission_index += 1;
        }
        let pairs = if matches!(reply, DiscoveryReply::EmptyLookup) {
            &[][..]
        } else {
            std::slice::from_ref(&new_pair)
        };
        let detail =
            quest_log::encode_quest_mission_track(pairs).map_err(|_| "mission lookup encode")?;
        write_frame(
            &mut server,
            &encode_command_result(1, sequence, command_id, CommandStatus::Accepted, &detail)?,
        )
        .await?;
        wait_for(owner, |panel| {
            !panel.tracking_pending() && panel.state.revision == Some(revision)
        })
        .await?;
        assert_eq!(panel(owner)?.state.log.view, log.view);
        assert_eq!(panel(owner)?.mission, Some(1));
        if matches!(reply, DiscoveryReply::NewerLine) {
            let mut line = discovered.clone();
            line.missions[0].done = true;
            let mut next = line.missions[0].clone();
            next.mission_index += 1;
            next.done = false;
            new_pair.mission_index = next.mission_index;
            line.missions.push(next);
            log.view = Some(QuestLogView::Line(line));
            sequence += 1;
            revision += 1;
            let delta = encode_quest_log_missions(&log).map_err(|_| "discovery delta encode")?;
            write_frame(
                &mut server,
                &encode_state_delta(1, sequence, 16, 0, revision, 1, &delta)?,
            )
            .await?;
            wait_for(owner, |panel| panel.state.revision == Some(revision)).await?;
        }
        if matches!(reply, DiscoveryReply::EmptyLookup) {
            link.quest_tracker_tick(tick_at);
            assert!(!panel(owner)?.tracking_pending());
            drop(app);
            task.await?;
            return Ok(());
        }
        link.quest_tracker_tick(tick_at);
        let frame = read_frame(&mut server).await?;
        let command = decode_wire_envelope(&frame)?.client_command(1)?;
        assert_eq!(command.command_type, 6318);
        let requested =
            decode_quest_mission_track(command.payload).map_err(|_| "automation request")?;
        assert_eq!(requested.len(), MAX_FREE_TRACKED_MISSIONS + 1);
        assert_eq!(requested.last(), Some(&new_pair));
        let cap = MAX_FREE_TRACKED_MISSIONS as u32;
        write_frame(
            &mut server,
            &encode_command_result(
                1,
                sequence + 1,
                command.command_id,
                CommandStatus::Rejected,
                &QuestMissionTrackRefusal::TrackingCapReached { cap }.encode(),
            )?,
        )
        .await?;
        wait_for(app.world().non_send::<HostOwner>(), |panel| {
            panel.state.refusal == Some(QuestRefusal::TrackingCapReached { cap })
        })
        .await?;
        app.update();
        let world = app.world_mut();
        let mut texts = world.query::<&Text>();
        assert!(
            texts
                .iter(world)
                .any(|text| text.0 == format!("Tracking limit reached ({cap} missions)"))
        );
        assert_eq!(
            panel(world.non_send::<HostOwner>())?.state.log.tracked,
            log.tracked
        );
        click_automation(&mut app, "Auto-track new quests: On")?;

        // Once a tracked mission completes, the enabled auto-remove sends the smaller selection.
        log.tracked[0].missions[0].done = true;
        let delta = encode_quest_log_missions(&log).map_err(|_| "completion delta encode")?;
        write_frame(
            &mut server,
            &encode_state_delta(1, sequence + 2, 16, revision, revision + 1, 1, &delta)?,
        )
        .await?;
        wait_for(app.world().non_send::<HostOwner>(), |panel| {
            panel.state.revision == Some(revision + 1)
        })
        .await?;
        let owner = app.world().non_send::<HostOwner>();
        owner
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .quest_tracker_tick(tick_at + Duration::from_secs(1));
        let frame = read_frame(&mut server).await?;
        let command = decode_wire_envelope(&frame)?.client_command(1)?;
        assert_eq!(command.command_type, 6318);
        let requested =
            decode_quest_mission_track(command.payload).map_err(|_| "auto-remove request")?;
        assert_eq!(requested.len(), MAX_FREE_TRACKED_MISSIONS - 1);
        assert!(requested.iter().all(|pair| pair.quest_index != 1));
        write_frame(
            &mut server,
            &encode_command_result(
                1,
                sequence + 3,
                command.command_id,
                CommandStatus::Accepted,
                &[],
            )?,
        )
        .await?;
        log.tracked.remove(0);
        let delta = encode_quest_log_missions(&log).map_err(|_| "cleanup delta encode")?;
        write_frame(
            &mut server,
            &encode_state_delta(1, sequence + 4, 16, revision + 1, revision + 2, 1, &delta)?,
        )
        .await?;
        wait_for(owner, |panel| panel.state.revision == Some(revision + 2)).await?;
        assert_eq!(panel(owner)?.state.log.tracked, log.tracked);
        drop(app);
        task.await?;
        Ok(())
    })
}

#[test]
fn journal_reduces_a_lapsed_tracker_in_one_replacement() -> Result<(), Error> {
    lapsed_tracker_case(LapseResolution::Manual)
}

#[test]
fn staged_cleanup_submits_when_progress_makes_it_fit() -> Result<(), Error> {
    lapsed_tracker_case(LapseResolution::Progress)
}

#[test]
fn staged_cleanup_submits_after_premium_renewal() -> Result<(), Error> {
    lapsed_tracker_case(LapseResolution::Renewal)
}

#[test]
fn staged_cleanup_retries_after_a_transient_refusal() -> Result<(), Error> {
    lapsed_tracker_case(LapseResolution::RateLimited)
}

#[test]
fn staged_manual_cleanup_retries_the_removal_that_made_it_fit() -> Result<(), Error> {
    lapsed_tracker_case(LapseResolution::ManualRetry)
}

#[test]
fn staged_clean_tracker_retries_additional_removals() -> Result<(), Error> {
    lapsed_tracker_case(LapseResolution::CleanRetry)
}

#[test]
fn staged_clear_tracker_retries_additional_removals() -> Result<(), Error> {
    lapsed_tracker_case(LapseResolution::ClearRetry)
}

enum LapseResolution {
    Manual,
    ManualRetry,
    CleanRetry,
    ClearRetry,
    Progress,
    Renewal,
    RateLimited,
}

fn lapsed_tracker_case(resolution: LapseResolution) -> Result<(), Error> {
    run_case(async move || {
        let (mut host, commands, outbox) = super::super::tests::host()?;
        let (client, mut server) = tokio::io::duplex(4096);
        let mut log = super::super::tests::quest_state().log;
        let Some(QuestLogView::Line(line)) = log.view.clone() else {
            return Err("journal line".into());
        };
        log.tracked = (0..MAX_FREE_TRACKED_MISSIONS + 2)
            .map(|index| {
                let mut mission = line.missions[0].clone();
                mission.mission_index = index as u32;
                mission.done = index == 0;
                QuestLine {
                    missions: vec![mission],
                    ..line.clone()
                }
            })
            .collect();
        let caps = [
            CAPABILITY_QUEST_LOG_V1,
            CAPABILITY_QUEST_MISSION_TRACKING_V1,
            CAPABILITY_QUEST_MISSION_TRACK_CAP_REFUSAL_V1,
        ];
        let snapshot = encode_quest_log_missions(&log).map_err(|_| "snapshot encode")?;
        let session = admit(client, &mut server, &caps, &snapshot).await?;
        let task = tokio::spawn(run_session(session, commands, outbox.clone()));
        wait_for(&host, |panel| panel.state.revision == Some(0)).await?;
        host.play.as_ref().ok_or("play")?.link.quest_set_open(true);
        let key = Key {
            generation: host.generation(),
            tab: Tab::Quests,
        };
        let mut state = State {
            key: Some(key),
            displayed_quest: Some(line.quest_index),
            displayed_mission: Some(1),
            ..default()
        };
        let values = Values::default();
        let cleanup = Action {
            key,
            kind: Kind::CleanTracker,
        };
        assert!(perform(&mut host, &mut state, cleanup, &values));
        let frame = read_frame(&mut server).await?;
        let command = decode_wire_envelope(&frame)?.client_command(1)?;
        assert_eq!(command.command_type, 6318);
        assert_eq!(
            decode_quest_mission_track(command.payload)
                .map_err(|_| "cleanup request")?
                .len(),
            MAX_FREE_TRACKED_MISSIONS + 1
        );
        let cap = MAX_FREE_TRACKED_MISSIONS as u32;
        write_frame(
            &mut server,
            &encode_command_result(
                1,
                1,
                command.command_id,
                CommandStatus::Rejected,
                &QuestMissionTrackRefusal::TrackingCapReached { cap }.encode(),
            )?,
        )
        .await?;
        wait_for(&host, |panel| {
            panel.state.refusal == Some(QuestRefusal::TrackingCapReached { cap })
        })
        .await?;

        assert!(perform(&mut host, &mut state, cleanup, &values));
        assert_eq!(panel(&host)?.state.log.tracked, log.tracked);
        assert!(
            model::quests(&panel(&host)?, 0, false)
                .status
                .contains("Untrack 1 more")
        );
        let sent_by_control = matches!(
            resolution,
            LapseResolution::Manual
                | LapseResolution::ManualRetry
                | LapseResolution::CleanRetry
                | LapseResolution::ClearRetry
        );
        let (mut revision, mut sequence, first_mission) = match resolution {
            LapseResolution::Progress | LapseResolution::RateLimited => {
                log.tracked.remove(1);
                let delta = encode_quest_log_missions(&log).map_err(|_| "progress delta encode")?;
                write_frame(&mut server, &encode_state_delta(1, 2, 16, 0, 1, 1, &delta)?).await?;
                wait_for(&host, |panel| panel.state.revision == Some(1)).await?;
                (1, 3, 2)
            }
            LapseResolution::Renewal => {
                outbox
                    .bevy_journal_premium_observation(Duration::ZERO)
                    .ok_or("renewal")?;
                assert_eq!(
                    panel(&host)?.mission_tracking_cap,
                    Some(MAX_PREMIUM_TRACKED_MISSIONS)
                );
                (0, 2, 1)
            }
            LapseResolution::CleanRetry => {
                log.tracked[1].missions[0].done = true;
                let delta = encode_quest_log_missions(&log).map_err(|_| "completion encode")?;
                write_frame(&mut server, &encode_state_delta(1, 2, 16, 0, 1, 1, &delta)?).await?;
                wait_for(&host, |panel| panel.state.revision == Some(1)).await?;
                assert!(perform(&mut host, &mut state, cleanup, &values));
                (1, 3, 2)
            }
            LapseResolution::ClearRetry => {
                assert!(perform(
                    &mut host,
                    &mut state,
                    Action {
                        key,
                        kind: Kind::ClearTracker
                    },
                    &values
                ));
                (0, 2, MAX_FREE_TRACKED_MISSIONS as u32 + 2)
            }
            LapseResolution::Manual | LapseResolution::ManualRetry => {
                assert!(perform(
                    &mut host,
                    &mut state,
                    Action {
                        key,
                        kind: Kind::Mission(line.quest_index, 1)
                    },
                    &values
                ));
                assert!(perform(
                    &mut host,
                    &mut state,
                    Action {
                        key,
                        kind: Kind::Track
                    },
                    &values
                ));
                (0, 2, 2)
            }
        };
        if !sent_by_control {
            host.play
                .as_ref()
                .ok_or("play")?
                .link
                .quest_tracker_tick(std::time::Instant::now());
            let status = model::quests(&panel(&host)?, 0, false).status;
            assert_eq!(status, "Waiting for server confirmation…");
        }
        let frame = read_frame(&mut server).await?;
        let command = decode_wire_envelope(&frame)?.client_command(1)?;
        assert_eq!(command.command_type, 6318);
        let replacement =
            decode_quest_mission_track(command.payload).map_err(|_| "lapse replacement")?;
        assert_eq!(
            replacement,
            (first_mission..MAX_FREE_TRACKED_MISSIONS as u32 + 2)
                .map(|mission_index| TrackedMission {
                    quest_index: line.quest_index,
                    mission_index
                })
                .collect::<Vec<_>>()
        );
        let mut command_id = command.command_id;
        if matches!(resolution, LapseResolution::RateLimited) {
            // Another progress update arrives while the attempted replacement is in flight.
            let removed = log.tracked.remove(1).missions[0].mission_index;
            let delta =
                encode_quest_log_missions(&log).map_err(|_| "intervening progress encode")?;
            write_frame(
                &mut server,
                &encode_state_delta(1, sequence, 16, revision, revision + 1, 1, &delta)?,
            )
            .await?;
            revision += 1;
            sequence += 1;
            write_frame(
                &mut server,
                &encode_command_result(1, sequence, command_id, CommandStatus::Rejected, &[])?,
            )
            .await?;
            wait_for(&host, |panel| {
                panel.state.revision == Some(revision) && !panel.tracking_pending()
            })
            .await?;
            assert_eq!(
                model::quests(&panel(&host)?, 0, false).status,
                "Applying staged removals…"
            );
            let link = &host.play.as_ref().ok_or("play")?.link;
            link.quest_tracker_tick(std::time::Instant::now());
            assert!(!panel(&host)?.tracking_pending());
            link.quest_tracker_tick(std::time::Instant::now() + Duration::from_secs(1));
            let frame = read_frame(&mut server).await?;
            let retry = decode_wire_envelope(&frame)?.client_command(1)?;
            assert_eq!(retry.command_type, 6318);
            let expected: Vec<_> = replacement
                .iter()
                .copied()
                .filter(|pair| pair.mission_index != removed)
                .collect();
            assert_eq!(decode_quest_mission_track(retry.payload), Ok(expected));
            command_id = retry.command_id;
            sequence += 1;
        }
        if matches!(
            resolution,
            LapseResolution::ManualRetry
                | LapseResolution::CleanRetry
                | LapseResolution::ClearRetry
        ) {
            // Let quest progress reach the native reducer while 6318 still awaits its reply.
            if let Some(last) = log.tracked.last_mut() {
                last.missions[0].done = true;
            }
            let delta =
                encode_quest_log_missions(&log).map_err(|_| "intervening progress encode")?;
            write_frame(
                &mut server,
                &encode_state_delta(1, sequence, 16, revision, revision + 1, 1, &delta)?,
            )
            .await?;
            revision += 1;
            sequence += 1;
            write_frame(
                &mut server,
                &encode_command_result(1, sequence, command_id, CommandStatus::Rejected, &[])?,
            )
            .await?;
            wait_for(&host, |panel| {
                panel.state.revision == Some(revision) && !panel.tracking_pending()
            })
            .await?;
            let link = &host.play.as_ref().ok_or("play")?.link;
            link.quest_tracker_tick(std::time::Instant::now() + Duration::from_secs(1));
            assert!(
                panel(&host)?.tracking_pending(),
                "full removal intent must remain retryable"
            );
            let frame = read_frame(&mut server).await?;
            let retry = decode_wire_envelope(&frame)?.client_command(1)?;
            assert_eq!(retry.command_type, 6318);
            assert_eq!(decode_quest_mission_track(retry.payload), Ok(replacement));
            command_id = retry.command_id;
            sequence += 1;
        }
        assert_eq!(panel(&host)?.state.log.tracked, log.tracked);
        write_frame(
            &mut server,
            &encode_command_result(1, sequence, command_id, CommandStatus::Accepted, &[])?,
        )
        .await?;
        log.tracked
            .retain(|line| line.missions[0].mission_index >= first_mission);
        let delta = encode_quest_log_missions(&log).map_err(|_| "replacement delta encode")?;
        write_frame(
            &mut server,
            &encode_state_delta(1, sequence + 1, 16, revision, revision + 1, 1, &delta)?,
        )
        .await?;
        wait_for(&host, |panel| panel.state.revision == Some(revision + 1)).await?;
        assert_eq!(panel(&host)?.state.log.tracked, log.tracked);
        drop(host);
        task.await?;
        Ok(())
    })
}

fn full_free_tracker() -> Result<quest_log::QuestState, Error> {
    let mut state = super::super::tests::quest_state();
    let Some(QuestLogView::Line(line)) = &state.log.view else {
        return Err("journal line".into());
    };
    state.mission_tracking = true;
    state.mission_tracking_cap_refusal = true;
    state.log.tracked = (1..=MAX_FREE_TRACKED_MISSIONS)
        .map(|index| QuestLine {
            quest_index: index as u32,
            ..line.clone()
        })
        .collect();
    Ok(state)
}

#[test]
fn background_tracker_poll_preserves_cap_refusal() -> Result<(), Error> {
    let (host, mut commands, outbox) = super::super::tests::host()?;
    outbox.bevy_journal_quest_state(full_free_tracker()?);
    let link = &host.play.as_ref().ok_or("play")?.link;
    link.open_quest_tracker();
    assert!(matches!(
        commands.try_recv()?,
        crate::combat_input::PlayCommand::QuestLog(_)
    ));
    let list = QuestLog {
        view: Some(QuestLogView::List(vec![QuestListEntry {
            quest_index: 73,
            completed: false,
        }])),
        ..default()
    };
    let accepted = oteryn_session::GatedCommandResult {
        command_id: 1,
        server_sequence: 1,
        status: CommandStatus::Accepted,
        payload: encode_quest_log(&list).map_err(|_| "list encode")?,
    };
    outbox.bevy_journal_quest_result(&accepted);
    link.quest_set_open(true);
    assert!(link.quest_select_mission(73, 1));
    assert!(link.quest_toggle_tracking(Some(73), Some(1)));
    assert!(matches!(
        commands.try_recv()?,
        crate::combat_input::PlayCommand::Feature(_)
    ));
    outbox.bevy_journal_tracking_refusal(MAX_FREE_TRACKED_MISSIONS as u32, Duration::ZERO);
    link.quest_toggle_tracker_automation(true);
    link.quest_tracker_tick(std::time::Instant::now());
    assert!(matches!(
        commands.try_recv()?,
        crate::combat_input::PlayCommand::QuestLog(_)
    ));
    let status = "Tracking limit reached (5 missions)";
    assert_eq!(
        quest_log::mission_tracking_status(&link.quest_panel()),
        status
    );
    outbox.bevy_journal_quest_result(&accepted);
    assert_eq!(
        quest_log::mission_tracking_status(&link.quest_panel()),
        status
    );
    link.quest_tracker_tick(std::time::Instant::now() + Duration::from_secs(5));
    assert!(matches!(
        commands.try_recv()?,
        crate::combat_input::PlayCommand::QuestLog(_)
    ));
    outbox.bevy_journal_quest_result(&oteryn_session::GatedCommandResult {
        command_id: 2,
        server_sequence: 2,
        status: CommandStatus::Rejected,
        payload: vec![],
    });
    assert_eq!(
        quest_log::mission_tracking_status(&link.quest_panel()),
        status
    );
    Ok(())
}

#[test]
fn older_premium_lease_cannot_override_a_newer_cap_refusal() -> Result<(), Error> {
    let (host, _commands, outbox) = super::super::tests::host()?;
    outbox.bevy_journal_quest_state(full_free_tracker()?);
    let link = &host.play.as_ref().ok_or("play")?.link;
    link.quest_set_open(true);
    assert!(link.quest_select_mission(73, 1));
    assert!(link.quest_toggle_tracking(Some(73), Some(1)));
    outbox.bevy_journal_tracking_refusal(5, Duration::from_secs(31));
    outbox
        .bevy_journal_premium_observation(Duration::from_secs(36))
        .ok_or("older observation")?;
    assert_eq!(link.quest_panel().mission_tracking_cap, Some(5));
    outbox
        .bevy_journal_premium_observation(Duration::ZERO)
        .ok_or("renewed observation")?;
    assert_eq!(link.quest_panel().mission_tracking_cap, Some(20));
    Ok(())
}

#[test]
fn journal_manual_refresh_reports_failure_after_tracking_refusal() -> Result<(), Error> {
    run_case(async || {
        let (mut host, commands, outbox) = super::super::tests::host()?;
        let (client, mut server) = tokio::io::duplex(4096);
        let state = full_free_tracker()?;
        let caps = [
            CAPABILITY_QUEST_LOG_V1,
            CAPABILITY_QUEST_MISSION_TRACKING_V1,
            CAPABILITY_QUEST_MISSION_TRACK_CAP_REFUSAL_V1,
        ];
        let snapshot = encode_quest_log_missions(&state.log).map_err(|_| "snapshot encode")?;
        let session = admit(client, &mut server, &caps, &snapshot).await?;
        let task = tokio::spawn(run_session(session, commands, outbox));
        wait_for(&host, |panel| panel.state.revision == Some(0)).await?;
        let link = &host.play.as_ref().ok_or("play")?.link;
        link.quest_set_open(true);
        assert!(link.quest_select_mission(73, 1));
        assert!(link.quest_toggle_tracking(Some(73), Some(1)));
        let frame = read_frame(&mut server).await?;
        let command = decode_wire_envelope(&frame)?.client_command(1)?;
        assert_eq!(command.command_type, 6318);
        let cap = MAX_FREE_TRACKED_MISSIONS as u32;
        write_frame(
            &mut server,
            &encode_command_result(
                1,
                1,
                command.command_id,
                CommandStatus::Rejected,
                &QuestMissionTrackRefusal::TrackingCapReached { cap }.encode(),
            )?,
        )
        .await?;
        wait_for(&host, |panel| {
            panel.state.refusal == Some(QuestRefusal::TrackingCapReached { cap })
        })
        .await?;
        let key = Key {
            generation: host.generation(),
            tab: Tab::Quests,
        };
        let mut state = State {
            key: Some(key),
            ..default()
        };
        assert!(perform(
            &mut host,
            &mut state,
            Action {
                key,
                kind: Kind::Refresh
            },
            &Values::default()
        ));
        let frame = read_frame(&mut server).await?;
        let command = decode_wire_envelope(&frame)?.client_command(1)?;
        assert_eq!(command.command_type, 22);
        assert_eq!(
            decode_quest_log_query(command.payload),
            Ok(QuestLogQuery::ListOnly)
        );
        write_frame(
            &mut server,
            &encode_command_result(1, 2, command.command_id, CommandStatus::Rejected, &[])?,
        )
        .await?;
        wait_for(&host, |panel| !panel.tracking_pending()).await?;
        let panel = panel(&host)?;
        assert_eq!(panel.state.refusal, Some(QuestRefusal::Rejected));
        assert_eq!(panel.mission_tracking_cap, Some(MAX_FREE_TRACKED_MISSIONS));
        drop(host);
        task.await?;
        Ok(())
    })
}
