use super::super::tests::{TestResult, app, frame, wait_for_writes};
use super::super::*;
use crate::play::screenshot::TestDir;

#[path = "pairing_tests.rs"]
mod pairing_tests;

#[derive(Clone, Copy)]
enum Delivery {
    HitFirst,
    StatusFirst,
    DefensiveHit,
    TwoAttackers,
    Legacy,
    FailedSave,
    LegacyNewTimer,
    LegacyAttributedHitFirst,
    LegacyAttributedStatusFirst,
    LegacyAmbiguousStatusFirst,
    LegacyAnonymousTwoHitFirst,
    LegacyAnonymousTwoStatusFirst,
    LegacyDelayedDefensiveHit { attributed: bool },
}

pub(in crate::bevy_shell::screenshots) fn run()
-> Result<(), crate::play::capture_test_support::Error> {
    run_delivery(Delivery::HitFirst)
}

fn run_delivery(delivery: Delivery) -> Result<(), crate::play::capture_test_support::Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async {
                    tokio::time::timeout(
                        std::time::Duration::from_secs(10),
                        pvp_screenshot_scenario(delivery),
                    )
                    .await?
                    .map_err(|error| error.to_string().into())
                })
        })?
        .join()
        .map_err(|_| "PvP screenshot scenario panicked")?
}

#[test]
fn pvp_screenshot_failed_save_is_not_retried_every_frame()
-> Result<(), crate::play::capture_test_support::Error> {
    run_delivery(Delivery::FailedSave)
}

#[test]
fn pvp_screenshot_status_first_saves_once() -> Result<(), crate::play::capture_test_support::Error>
{
    run_delivery(Delivery::StatusFirst)
}

#[test]
fn pvp_screenshot_defensive_hit_cannot_suppress_another_attacker()
-> Result<(), crate::play::capture_test_support::Error> {
    run_delivery(Delivery::DefensiveHit)
}

#[test]
fn pvp_screenshot_legacy_status_does_not_double_save()
-> Result<(), crate::play::capture_test_support::Error> {
    run_delivery(Delivery::Legacy)
}

#[test]
fn pvp_screenshot_legacy_status_counts_only_the_new_timer()
-> Result<(), crate::play::capture_test_support::Error> {
    run_delivery(Delivery::LegacyNewTimer)
}

#[test]
fn pvp_screenshot_saves_each_attacker_from_one_frame()
-> Result<(), crate::play::capture_test_support::Error> {
    run_delivery(Delivery::TwoAttackers)
}

#[test]
fn pvp_screenshot_legacy_attributed_hit_first_saves_once()
-> Result<(), crate::play::capture_test_support::Error> {
    run_delivery(Delivery::LegacyAttributedHitFirst)
}

#[test]
fn pvp_screenshot_legacy_attributed_status_first_saves_once()
-> Result<(), crate::play::capture_test_support::Error> {
    run_delivery(Delivery::LegacyAttributedStatusFirst)
}

#[test]
fn pvp_screenshot_legacy_multiple_recent_statuses_stay_ambiguous()
-> Result<(), crate::play::capture_test_support::Error> {
    run_delivery(Delivery::LegacyAmbiguousStatusFirst)
}

#[test]
fn pvp_screenshot_legacy_anonymous_two_attackers_save_twice()
-> Result<(), crate::play::capture_test_support::Error> {
    run_delivery(Delivery::LegacyAnonymousTwoHitFirst)
}

#[test]
fn pvp_screenshot_legacy_anonymous_two_status_first_save_twice()
-> Result<(), crate::play::capture_test_support::Error> {
    run_delivery(Delivery::LegacyAnonymousTwoStatusFirst)
}

#[test]
fn pvp_screenshot_legacy_delayed_defensive_hit_cannot_consume_paralysis()
-> Result<(), crate::play::capture_test_support::Error> {
    run_delivery(Delivery::LegacyDelayedDefensiveHit { attributed: false })?;
    run_delivery(Delivery::LegacyDelayedDefensiveHit { attributed: true })
}

async fn pvp_screenshot_scenario(delivery: Delivery) -> TestResult {
    use oteryn_session::test_support::wire;
    use std::time::Duration;
    use wire::{analyser::*, party_skull::*};

    let placed = matches!(
        delivery,
        Delivery::HitFirst
            | Delivery::FailedSave
            | Delivery::StatusFirst
            | Delivery::DefensiveHit
            | Delivery::TwoAttackers
    );
    let identified = placed
        || matches!(
            delivery,
            Delivery::LegacyAttributedHitFirst
                | Delivery::LegacyAttributedStatusFirst
                | Delivery::LegacyAmbiguousStatusFirst
                | Delivery::LegacyDelayedDefensiveHit { attributed: true }
        );
    let status_first = matches!(
        delivery,
        Delivery::StatusFirst
            | Delivery::LegacyAttributedStatusFirst
            | Delivery::LegacyAmbiguousStatusFirst
            | Delivery::LegacyAnonymousTwoStatusFirst
    );
    let delayed_legacy = matches!(delivery, Delivery::LegacyDelayedDefensiveHit { .. });
    let hit_step = if delayed_legacy { 4 } else { 3 };
    let use_receipt_clock = matches!(
        delivery,
        Delivery::HitFirst
            | Delivery::FailedSave
            | Delivery::LegacyNewTimer
            | Delivery::LegacyAttributedHitFirst
            | Delivery::LegacyAttributedStatusFirst
            | Delivery::LegacyAmbiguousStatusFirst
            | Delivery::LegacyAnonymousTwoHitFirst
            | Delivery::LegacyAnonymousTwoStatusFirst
            | Delivery::LegacyDelayedDefensiveHit { .. }
    );
    let mut caps = vec![CAPABILITY_ANALYSER_V1, CAPABILITY_PARTY_SKULL_V1];
    if identified {
        caps.extend([
            CAPABILITY_ANALYSER_HIT_ATTRIBUTION_V1,
            CAPABILITY_PVP_SITUATION_ID_V1,
        ]);
    }
    if placed {
        caps.push(CAPABILITY_PVP_SITUATION_ATTACKER_V1);
    }
    let (mut app, fixture, mut peer, runner) = start_scenario(&caps).await?;

    let start = app
        .world()
        .resource::<Time<Real>>()
        .last_update()
        .ok_or("test clock")?;
    let advance = |app: &mut App, seconds| {
        app.world_mut()
            .resource_mut::<Time<Real>>()
            .update_with_instant(start + Duration::from_secs(seconds));
        app.update();
    };
    let mut sequence = 0;
    let steps: &[(u64, &[u64], usize)] = match delivery {
        Delivery::HitFirst => &[(0, &[], 0), (3, &[9], 1), (6, &[9, 10], 1)],
        Delivery::FailedSave => &[(0, &[], 0), (3, &[9], 1)],
        Delivery::StatusFirst => &[(0, &[], 0), (3, &[9], 1)],
        Delivery::DefensiveHit => &[(0, &[], 0), (3, &[9], 1)],
        Delivery::Legacy => &[(0, &[], 0), (3, &[9], 0)],
        Delivery::LegacyNewTimer => &[(0, &[60000], 0), (2, &[69000, 58000], 1)],
        Delivery::TwoAttackers => &[(0, &[], 0), (3, &[9, 10], 2)],
        Delivery::LegacyAttributedHitFirst => &[(0, &[], 0), (3, &[9], 0)],
        Delivery::LegacyAttributedStatusFirst => &[(0, &[], 0), (3, &[9], 1)],
        Delivery::LegacyAmbiguousStatusFirst => &[(0, &[], 0), (2, &[9], 1), (4, &[9, 10], 1)],
        Delivery::LegacyAnonymousTwoHitFirst => &[(0, &[], 0), (3, &[9, 10], 1)],
        Delivery::LegacyAnonymousTwoStatusFirst => &[(0, &[], 0), (3, &[9, 10], 2)],
        // Only C's paralysis creates an incoming situation. B supplies the sole hit receipt.
        Delivery::LegacyDelayedDefensiveHit { .. } => &[(0, &[], 0), (4, &[9], 1)],
    };
    for &(seconds, ids, captures) in steps {
        if seconds == hit_step && !status_first {
            sequence += 1;
            deliver_hit(&app, &mut peer, sequence, identified.then_some(17)).await?;
            if matches!(
                delivery,
                Delivery::TwoAttackers | Delivery::LegacyAnonymousTwoHitFirst
            ) {
                sequence += 1;
                deliver_hit(&app, &mut peer, sequence, identified.then_some(18)).await?;
            }
            if use_receipt_clock {
                // The frame clock drives polling. Pairing uses the mailbox receipt times.
                let hit_at = if delayed_legacy
                    || matches!(delivery, Delivery::HitFirst | Delivery::FailedSave)
                {
                    start
                } else {
                    start + Duration::from_secs(seconds - 1)
                };
                active_link(&app)?
                    .set_pvp_hit_receipt_for_test(hit_at)
                    .ok_or("incoming hit receipt")?;
            }
            app.update();
            if !placed {
                complete_automatic_capture(&mut app)?;
            }
            assert_eq!(
                std::fs::read_dir(fixture.path())?.count(),
                usize::from(!placed)
            );
        }
        advance(&mut app, seconds);
        sequence += 1;
        let status = PvpStatus {
            points_milli: [0; 3],
            red_limits_milli: [3000; 3],
            black_limits_milli: [6000; 3],
            skull: 0,
            remaining_ms: 0,
            situations: ids
                .iter()
                .map(|id| PvpSituation {
                    incoming: true,
                    situation_id: identified.then_some(*id),
                    attacker_placement: placed.then(|| {
                        // B's defensive hit has a receipt. C's hostile paralysis only
                        // appears as a new incoming situation in the status reply.
                        let marker = if matches!(delivery, Delivery::DefensiveHit) || *id == 10 {
                            18
                        } else {
                            17
                        };
                        [marker; 16]
                    }),
                    remaining_ms: if matches!(delivery, Delivery::LegacyNewTimer) {
                        *id
                    } else {
                        9000
                    },
                })
                .collect(),
        };
        reply_status(&app, &mut peer, sequence, &status).await?;
        if use_receipt_clock {
            active_link(&app)?
                .set_pvp_status_receipt_for_test(start + Duration::from_secs(seconds))
                .ok_or("PvP status receipt")?;
        }
        assert_eq!(
            active_link(&app)?
                .party_skull_panel()
                .incoming_ids
                .as_deref(),
            identified.then_some(ids)
        );
        app.update();
        let requested = app
            .world_mut()
            .query::<&Screenshot>()
            .iter(app.world())
            .count();
        assert_eq!(
            requested,
            usize::from(captures != 0),
            "screenshot requests after PvP status {ids:?}"
        );
        if matches!(delivery, Delivery::FailedSave) && captures != 0 {
            // A file where the directory was makes the write fail.
            std::fs::remove_dir_all(fixture.path())?;
            std::fs::write(fixture.path(), b"")?;
            complete_automatic_capture(&mut app)?;
            for _ in 0..3 {
                app.update();
                let pending = app
                    .world_mut()
                    .query::<&Screenshot>()
                    .iter(app.world())
                    .count();
                assert_eq!(pending, 0, "a failed situation is not captured again");
            }
            std::fs::remove_file(fixture.path())?;
            std::fs::create_dir(fixture.path())?;
            return Ok(());
        }
        let before = std::fs::read_dir(fixture.path())?.count();
        for saved in 1..=captures {
            complete_automatic_capture(&mut app)?;
            assert_eq!(std::fs::read_dir(fixture.path())?.count(), before + saved);
            app.update();
        }
    }
    if status_first {
        sequence += 1;
        deliver_hit(&app, &mut peer, sequence, identified.then_some(17)).await?;
        if placed {
            let now = app
                .world()
                .resource::<Time<Real>>()
                .last_update()
                .ok_or("test clock")?;
            active_link(&app)?
                .set_pvp_hit_receipt_for_test(now)
                .ok_or("incoming hit receipt")?;
        } else if use_receipt_clock {
            active_link(&app)?
                .set_pvp_hit_receipt_for_test(start + Duration::from_secs(4))
                .ok_or("incoming hit receipt")?;
        }
        app.update();
        let requested = app
            .world_mut()
            .query::<&Screenshot>()
            .iter(app.world())
            .count();
        let ambiguous = matches!(delivery, Delivery::LegacyAmbiguousStatusFirst);
        assert_eq!(
            requested,
            usize::from(ambiguous),
            "the hit arrived after the status readback"
        );
        if ambiguous {
            complete_automatic_capture(&mut app)?;
        }
    }
    let saved = match delivery {
        Delivery::LegacyAmbiguousStatusFirst => 3,
        Delivery::HitFirst
        | Delivery::TwoAttackers
        | Delivery::LegacyAnonymousTwoHitFirst
        | Delivery::LegacyAnonymousTwoStatusFirst
        | Delivery::LegacyDelayedDefensiveHit { .. } => 2,
        Delivery::StatusFirst
        | Delivery::DefensiveHit
        | Delivery::Legacy
        | Delivery::FailedSave
        | Delivery::LegacyNewTimer
        | Delivery::LegacyAttributedHitFirst
        | Delivery::LegacyAttributedStatusFirst => 1,
    };
    app.update();
    assert_eq!(
        app.world_mut()
            .query::<&Screenshot>()
            .iter(app.world())
            .count(),
        0,
        "no further PvP screenshot is queued"
    );
    assert_eq!(std::fs::read_dir(fixture.path())?.count(), saved);
    drop(app);
    runner.await?;
    Ok(())
}

async fn reply_status(
    app: &App,
    peer: &mut tokio::io::DuplexStream,
    sequence: u64,
    status: &oteryn_session::test_support::wire::party_skull::PvpStatus,
) -> TestResult {
    let command_id = read_status_poll(peer).await?;
    send_status_reply(app, peer, sequence, command_id, status).await
}

async fn read_status_poll(
    peer: &mut tokio::io::DuplexStream,
) -> Result<u64, Box<dyn std::error::Error>> {
    use oteryn_session::{read_frame, test_support::wire};
    use wire::party_skull::COMMAND_TYPE_PARTY_SKULL_QUERY;

    let packet = read_frame(peer).await?;
    let command = wire::decode_wire_envelope(&packet)?.client_command(1)?;
    assert_eq!(command.command_type, COMMAND_TYPE_PARTY_SKULL_QUERY);
    assert_eq!(command.payload, [8, 1]);
    Ok(command.command_id)
}

async fn send_status_reply(
    app: &App,
    peer: &mut tokio::io::DuplexStream,
    sequence: u64,
    command_id: u64,
    status: &oteryn_session::test_support::wire::party_skull::PvpStatus,
) -> TestResult {
    use oteryn_session::{test_support::wire, write_frame};

    let payload = status.encode().map_err(|error| format!("{error:?}"))?;
    write_frame(
        peer,
        &wire::encode_command_result(
            1,
            sequence,
            command_id,
            wire::CommandStatus::Accepted,
            &payload,
        )?,
    )
    .await?;
    while active_link(app)?.party_skull_panel().pending {
        tokio::task::yield_now().await;
    }
    Ok(())
}

async fn start_scenario(
    caps: &[u32],
) -> Result<
    (
        App,
        TestDir,
        tokio::io::DuplexStream,
        tokio::task::JoinHandle<()>,
    ),
    Box<dyn std::error::Error>,
> {
    use oteryn_session::{Admission, Session, read_frame, test_support::wire, write_frame};
    use std::time::Duration;
    use wire::analyser::*;

    let id = |marker| {
        let mut id = [marker; 16];
        id[6] = 0x70;
        id[8] = 0x80;
        id
    };
    let (client, mut peer) = tokio::io::duplex(64 * 1024);
    // Buffer the handshake so the main test can drive each later exchange in order.
    write_frame(
        &mut peer,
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
    let spatial =
        wire::world_spatial::encode_world_spatial(&wire::world_spatial::WorldSpatialObservation {
            content_generation: [17; 32],
            actor_position: wire::world_spatial::ActorPosition {
                x: 100,
                y: 100,
                floor: 7,
            },
        });
    let objects = wire::world_object::encode_world_object_overlay_snapshot(&[])
        .map_err(|error| format!("{error:?}"))?;
    for frame in wire::encode_single_chunk_snapshot(
        1,
        1,
        0,
        &[
            wire::DomainSnapshot {
                domain_id: 1,
                revision: 1,
                snapshot_type: 1,
                payload: &spatial,
            },
            wire::DomainSnapshot {
                domain_id: 2,
                revision: 1,
                snapshot_type: 1,
                payload: &objects,
            },
            wire::DomainSnapshot {
                domain_id: STATE_DOMAIN_ACTOR_ANALYSER,
                revision: 1,
                snapshot_type: SNAPSHOT_TYPE_ANALYSER_V1,
                payload: &[],
            },
        ],
    )? {
        write_frame(&mut peer, &frame).await?;
    }
    let session = Session::admit(
        client,
        Admission {
            appearance_items: None,
            schema_revision: 1,
            character_id: wire::CharacterId::decode(&id(4))?,
            admission_material: b"grant",
            client_build_id: "pvp-screenshot-test",
            supported_capabilities: caps,
            deadline: Duration::from_secs(5),
        },
    )
    .await?;
    read_frame(&mut peer).await?; // ClientBootstrap

    let (link, commands, outbox) = crate::play::play_channel();
    let runner = tokio::spawn(crate::play::run_session(session, commands, outbox));
    while !link.party_skull_panel().selected {
        tokio::task::yield_now().await;
    }
    let fixture = TestDir::new()?;
    let mut app = app(fixture.path(), false)?;
    {
        let mut owner = app.world_mut().non_send_mut::<HostOwner>();
        owner.settings.preferences.screenshots.on_player_attacking = true;
        owner.play = Some(crate::bevy_shell::owner::ActivePlay {
            link,
            view: crate::play::PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?,
        });
    }

    Ok((app, fixture, peer, runner))
}

async fn deliver_hit(
    app: &App,
    peer: &mut tokio::io::DuplexStream,
    sequence: u64,
    attacker: Option<u8>,
) -> TestResult {
    use oteryn_session::{test_support::wire, write_frame};
    use wire::analyser::*;
    let mut hits = AnalyserPendingQueue::default();
    let received = active_link(app)?.analyser_panel().received;
    let attacker = attacker.map(|marker| wire::world_spatial_entities::EntityRef {
        identity: [marker; 16],
        generation: 1,
    });
    hits.push_attributed(
        &AnalyserFact::DamageInput {
            value: std::num::NonZeroU32::MIN,
            element: wire::damage_element::DamageElement::Physical,
            source: AnalyserDamageSource::Player,
        },
        attacker.as_ref(),
    )
    .map_err(|error| format!("{error:?}"))?;
    let facts = hits.take_batch().ok_or("player hit fact")?;
    write_frame(
        peer,
        &wire::encode_state_delta(
            1,
            sequence,
            STATE_DOMAIN_ACTOR_ANALYSER,
            received + 1,
            received + 2,
            DELTA_TYPE_ANALYSER_FACTS_V1,
            &facts,
        )?,
    )
    .await?;
    while active_link(app)?.analyser_panel().received == received {
        tokio::task::yield_now().await;
    }
    Ok(())
}

fn active_link(app: &App) -> Result<&crate::play::PlayLink, &'static str> {
    app.world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .map(|play| &play.link)
        .ok_or("active play")
}

fn complete_automatic_capture(app: &mut App) -> TestResult {
    complete_automatic_capture_with(app, frame())
}

fn complete_automatic_capture_with(app: &mut App, image: Image) -> TestResult {
    let entity = app
        .world_mut()
        .query_filtered::<Entity, With<Screenshot>>()
        .single(app.world())?;
    app.world_mut()
        .trigger(ScreenshotCaptured { entity, image });
    app.world_mut().despawn(entity);
    wait_for_writes(app)
}
