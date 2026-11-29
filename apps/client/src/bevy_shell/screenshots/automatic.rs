//! Readbacks are scoped to the current play session and share the ordered screenshot writer.
use super::*;
use crate::play::screenshot::{CaptureAction, ScreenshotBatch};
use std::time::Instant;

#[derive(Default)]
pub(in crate::bevy_shell) struct State {
    generation: Option<u64>,
}

pub(super) struct Completed {
    generation: u64,
    game_only: bool,
    readback_epoch: u64,
    activity: Option<u64>,
    at: Instant,
    result: AutomaticResult,
    manual: bool,
}

enum AutomaticResult {
    Buffered(io::Result<Pixels>),
    Saved(io::Result<Vec<PathBuf>>, ScreenshotBatch, bool),
}

impl Completed {
    pub(super) fn apply(self, owner: &mut HostOwner) {
        let current = current(owner, self.generation, self.game_only, self.readback_epoch)
            && activity(owner) == self.activity;
        if owner.generation() != self.generation || (!self.manual && !current) {
            return;
        }
        match self.result {
            AutomaticResult::Buffered(Ok(frame)) => {
                owner.settings.buffer_screenshot(self.at, frame)
            }
            AutomaticResult::Saved(Ok(paths), _, _) => {
                owner.status = format!("Saved {} screenshot(s)", paths.len())
            }
            AutomaticResult::Saved(Err(error), batch, consumed) => {
                if current && consumed {
                    owner.settings.restore_screenshot_batch(batch);
                }
                owner.status = format!("Screenshot failed: {error}");
            }
            AutomaticResult::Buffered(Err(error)) => {
                owner.status = format!("Screenshot failed: {error}");
            }
        }
    }
}

fn activity(owner: &HostOwner) -> Option<u64> {
    owner
        .play
        .as_ref()
        .map(|play| play.link.activity_generation())
}

fn current(owner: &HostOwner, generation: u64, game_only: bool, readback_epoch: u64) -> bool {
    owner.generation() == generation
        && owner.settings.screenshot_readback_epoch() == readback_epoch
        && owner.play.is_some()
        && owner.settings.preferences.screenshots.effective().game_only == game_only
}

fn prepare(owner: &mut HostOwner, at: Instant) -> CaptureAction {
    owner
        .settings
        .prepare_screenshots(at, owner.play.as_ref().map(|play| &play.link))
}

#[allow(
    clippy::too_many_arguments,
    reason = "Shares the frame readback with the F12 consumer"
)]
pub(in crate::bevy_shell) fn observe(
    commands: &mut Commands,
    owner: &mut HostOwner,
    viewport: WorldViewport,
    state: &mut State,
    occupied: bool,
    clock: &Time<Real>,
    writes: &Writes,
    manual: Option<&PlayerCapture>,
) -> Option<Entity> {
    let generation = owner.play.as_ref().map(|_| owner.generation());
    if state.generation != generation {
        owner.settings.reset_screenshot_session();
        state.generation = generation;
    }
    let generation = generation?;
    let at = clock.last_update().unwrap_or(clock.startup());
    let automatic = prepare(owner, at);
    let action = if manual.is_some() {
        CaptureAction::Save
    } else {
        automatic
    };
    if matches!(action, CaptureAction::Idle) || writes.automatic || writes.is_full() || occupied {
        return None;
    }
    let game_only = owner.settings.preferences.screenshots.effective().game_only;
    let captured_activity = activity(owner);
    let readback_epoch = owner.settings.screenshot_readback_epoch();
    let triggers = owner.settings.pending_screenshot_triggers();
    let crop = game_only.then_some(viewport);
    let directory = manual.map(|request| request.directory.clone());
    if directory.is_some() {
        owner.status = "Capturing screenshot…".into();
    }
    let entity = commands
        .spawn(Screenshot::primary_window())
        .observe(
            move |event: On<ScreenshotCaptured>,
                  mut owner: NonSendMut<HostOwner>,
                  mut writes: NonSendMut<Writes>,
                  clock: Res<Time<Real>>| {
                if owner.generation() != generation || activity(&owner) != captured_activity {
                    return;
                }
                let manual = directory.is_some();
                let same_crop = current(&owner, generation, game_only, readback_epoch);
                if writes.is_full() {
                    if manual {
                        owner.status = "Screenshot failed: write queue is full".into();
                    }
                    return;
                }
                let current_triggers = owner.settings.pending_screenshot_triggers();
                if !manual
                    && (!same_crop
                        || (matches!(action, CaptureAction::Save)
                            && !triggers.into_iter().zip(current_triggers).any(
                                |(original, current)| original.is_some() && original == current,
                            )
                            && !owner.settings.manual_capture_requested()))
                {
                    return;
                }
                let at = clock.last_update().unwrap_or(clock.startup());
                let batch = match action {
                    CaptureAction::Idle => return,
                    CaptureAction::Buffer => None,
                    CaptureAction::Save => {
                        if let Some(directory) = &directory {
                            if !same_crop {
                                let image = event.image.clone();
                                let directory = directory.clone();
                                writes.push(Box::new(move || {
                                    Completion::Manual(generation, save(image, &directory, crop))
                                }));
                                return;
                            }
                            Some(
                                owner
                                    .settings
                                    .manual_screenshot_batch(at, directory.clone()),
                            )
                        } else {
                            let pvp = triggers[3].is_some() && triggers[3] == current_triggers[3];
                            Some((owner.settings.submit_screenshot(at, pvp), true))
                        }
                    }
                };
                let image = event.image.clone();
                writes.automatic = true;
                writes.queued.push_back(Box::new(move || {
                    let pixels = pixels(image, crop);
                    let result = if let Some((batch, consumed)) = batch {
                        AutomaticResult::Saved(
                            pixels.and_then(|pixels| batch.save(&pixels)),
                            batch,
                            consumed,
                        )
                    } else {
                        AutomaticResult::Buffered(pixels)
                    };
                    Completion::Automatic(Completed {
                        generation,
                        game_only,
                        activity: captured_activity,
                        readback_epoch,
                        at,
                        result,
                        manual,
                    })
                }));
            },
        )
        .id();
    Some(entity)
}

#[cfg(test)]
pub(super) mod pvp_test {
    use super::super::tests::{TestResult, app, frame, wait_for_writes};
    use super::super::*;
    use crate::play::screenshot::TestDir;

    #[derive(Clone, Copy)]
    enum Delivery {
        HitFirst,
        StatusFirst,
        DefensiveHit,
        TwoAttackers,
        Legacy,
        LegacyNewTimer,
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
    fn pvp_screenshot_status_first_saves_once()
    -> Result<(), crate::play::capture_test_support::Error> {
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

    async fn pvp_screenshot_scenario(delivery: Delivery) -> TestResult {
        use oteryn_session::{Admission, Session, read_frame, test_support::wire, write_frame};
        use std::time::Duration;
        use wire::{analyser::*, party_skull::*};

        let id = |marker| {
            let mut id = [marker; 16];
            id[6] = 0x70;
            id[8] = 0x80;
            id
        };
        let identified = !matches!(delivery, Delivery::Legacy | Delivery::LegacyNewTimer);
        let mut caps = vec![CAPABILITY_ANALYSER_V1, CAPABILITY_PARTY_SKULL_V1];
        if identified {
            caps.extend([
                CAPABILITY_ANALYSER_HIT_ATTRIBUTION_V1,
                CAPABILITY_PVP_SITUATION_ID_V1,
                CAPABILITY_PVP_SITUATION_ATTACKER_V1,
            ]);
        }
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
                selected_capabilities: &caps,
            })?,
        )
        .await?;
        let spatial = wire::world_spatial::encode_world_spatial(
            &wire::world_spatial::WorldSpatialObservation {
                content_generation: [17; 32],
                actor_position: wire::world_spatial::ActorPosition {
                    x: 100,
                    y: 100,
                    floor: 7,
                },
            },
        );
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
                supported_capabilities: &caps,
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
                view: crate::play::PlayView::new(
                    oteryn_renderer::TileCoord::new(100, 100),
                    7,
                    &[],
                )?,
            });
        }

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
            Delivery::HitFirst => &[(0, &[], 0), (3, &[9], 0), (6, &[9, 10], 1)],
            Delivery::StatusFirst => &[(0, &[], 0), (3, &[9], 1)],
            Delivery::DefensiveHit => &[(0, &[], 0), (3, &[9], 1)],
            Delivery::Legacy => &[(0, &[], 0), (3, &[9], 0)],
            Delivery::LegacyNewTimer => &[(0, &[60000], 0), (2, &[69000, 58000], 1)],
            Delivery::TwoAttackers => &[(0, &[], 0), (3, &[9, 10], 0)],
        };
        for &(seconds, ids, captures) in steps {
            if seconds == 3 && !matches!(delivery, Delivery::StatusFirst) {
                sequence += 1;
                deliver_hit(&app, &mut peer, sequence, identified.then_some(17)).await?;
                if matches!(delivery, Delivery::HitFirst) {
                    // The frame clock drives polling. Pairing uses the mailbox receipt times.
                    active_link(&app)?
                        .set_pvp_hit_receipt_for_test(start)
                        .ok_or("incoming hit receipt")?;
                }
                let captures = if matches!(delivery, Delivery::TwoAttackers) {
                    sequence += 1;
                    deliver_hit(&app, &mut peer, sequence, Some(18)).await?;
                    2
                } else {
                    1
                };
                for saved in 1..=captures {
                    app.update();
                    complete_automatic_capture(&mut app)?;
                    assert_eq!(std::fs::read_dir(fixture.path())?.count(), saved);
                }
            }
            advance(&mut app, seconds);
            let packet = read_frame(&mut peer).await?;
            let command = wire::decode_wire_envelope(&packet)?.client_command(1)?;
            assert_eq!(command.command_type, COMMAND_TYPE_PARTY_SKULL_QUERY);
            assert_eq!(command.payload, [8, 1]);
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
                        attacker_placement: identified.then(|| {
                            // B's defensive hit has a receipt. C's hostile paralysis only
                            // appears as a new incoming situation in the status reply.
                            let marker = if matches!(delivery, Delivery::DefensiveHit) || *id == 10
                            {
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
            let payload = status.encode().map_err(|error| format!("{error:?}"))?;
            write_frame(
                &mut peer,
                &wire::encode_command_result(
                    1,
                    sequence,
                    command.command_id,
                    wire::CommandStatus::Accepted,
                    &payload,
                )?,
            )
            .await?;
            while active_link(&app)?.party_skull_panel().pending {
                tokio::task::yield_now().await;
            }
            if matches!(delivery, Delivery::HitFirst | Delivery::LegacyNewTimer) {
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
                requested, captures,
                "screenshot requests after PvP status {ids:?}"
            );
            if captures != 0 {
                complete_automatic_capture(&mut app)?;
            }
        }
        if matches!(delivery, Delivery::StatusFirst) {
            sequence += 1;
            deliver_hit(&app, &mut peer, sequence, Some(17)).await?;
            app.update();
            let requested = app
                .world_mut()
                .query::<&Screenshot>()
                .iter(app.world())
                .count();
            assert_eq!(requested, 0, "the hit arrived after the status readback");
        }
        let saved = match delivery {
            Delivery::HitFirst | Delivery::DefensiveHit | Delivery::TwoAttackers => 2,
            Delivery::StatusFirst | Delivery::Legacy | Delivery::LegacyNewTimer => 1,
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
        let entity = app
            .world_mut()
            .query_filtered::<Entity, With<Screenshot>>()
            .single(app.world())?;
        app.world_mut().trigger(ScreenshotCaptured {
            entity,
            image: frame(),
        });
        app.world_mut().despawn(entity);
        wait_for_writes(app)
    }
}
