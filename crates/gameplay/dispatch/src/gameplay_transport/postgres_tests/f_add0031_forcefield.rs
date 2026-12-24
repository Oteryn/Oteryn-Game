//! Replays the donor's Newhaven forcefield, profession kit and hunting milestones.
use super::fixture::{Harness, debug, id, run};
use super::house_transfer_fixtures::{RecoverySource, prepare_owned_session_request};
use super::tutorial_vitals_fixture::{admit, native_asset_revisions, publish_native_activation};
use super::{AdmittedSession, Dependencies, TestResult, prepare_current_session};
use crate::content::NativeEntryStart;
use crate::content::channel_content_pin::ChannelContentPin;
use crate::foundation::{AuthenticatedTransportRefV1, ChannelId, MovementLocalPosition, WorldId};
use crate::gameplay_transport::capabilities::{OfferedCapability, SelectedCapabilities};
use crate::gameplay_transport::connection::{
    ConnectionEnd, ControlLossResult, FirstEntryOutcome, FreshAdmissionAuthority, ResumeAttempt,
};
use crate::gameplay_transport::tcp_tls::{FAIL_FRAME_WRITE, read_frame, write_frame};
use crate::gameplay_transport::{ComposedFreshAdmission, detect_parked_command, fixture_checkout};
use crate::map::boot::{BootPins, BundleWorld};
use crate::map::overlay::{TilePos, map_revision};
use oteryn_gameplay_quests::tutorial::{
    FORCEFIELD_ARRIVAL, ISLET_TEMPLE, TutorialProgress, TutorialStep,
};
use oteryn_protocol_oteryn::tutorial_notices::{
    CAPABILITY_TUTORIAL_NOTICES_V1, STATE_DOMAIN_TUTORIAL_NOTICES, TutorialNotice,
    decode_tutorial_notice,
};
use oteryn_protocol_oteryn::world_spatial::{self, StepDirection, StepDisposition};
use oteryn_protocol_oteryn::{ClientCommandValue, CommandStatus, MessageType};
use oteryn_world_bundle::{bundle, sector};
use std::collections::BTreeMap;
use std::time::Duration;
use tokio::io::AsyncWriteExt;

// Crystal 201189f8 data-global/scripts/quests/newhaven/movement_select_vocation.lua:27-33,43-51.
const FORCEFIELD: (u16, u16) = (32538, 32514);
const LANDING: (u16, u16) = (32544, 32515);
// Crystal 201189f8 data-global/scripts/quests/newhaven/movement_update_tutorial_hunting.lua:9-11,17-19.
const HUNTING_WEST: (u16, u16) = (32561, 32485);
const HUNTING_EAST: (u16, u16) = (32562, 32485);

#[test]
fn newhaven_forcefield_and_hunting_steps_publish_ordered_hints_and_one_starter_kit() -> TestResult {
    scenario(
        false,
        "newhaven_forcefield_and_hunting_steps_publish_ordered_hints_and_one_starter_kit",
    )
}

#[test]
fn lost_forcefield_step_ack_resumes_without_replaying_progress_kit_or_hint() -> TestResult {
    scenario(
        true,
        "lost_forcefield_step_ack_resumes_without_replaying_progress_kit_or_hint",
    )
}

/// The first step still owes the forcefield transition, so it reads its fence and progress. A
/// holder that is busy for those reads used to refuse it in every direction, without an event.
#[test]
fn a_newhaven_step_waits_for_the_holder_and_settled_progress_is_not_read_again() -> TestResult {
    const NAME: &str =
        "a_newhaven_step_waits_for_the_holder_and_settled_progress_is_not_read_again";
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run(NAME, || {
        run(async |admin| {
            let h = Harness::create_newhaven(admin, "tutorial_step_holder").await?;
            let request = prepare_current_session(&h).await?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let world = WorldId::decode(&id(42)).map_err(debug)?;
            let channel = ChannelId::decode(&id(43)).map_err(debug)?;
            let (controller, pin) =
                super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                    world,
                    "content-1",
                )?;
            publish_native_activation(&h, &pin).await?;
            let active = controller.active().ok_or("active generation")?;
            native_asset_revisions(&h, active).await?;
            let map = route_map(world, channel)?;
            let cells = map.movement_cells(pin.qualified_room().movement_cells())?;
            let (x, y, floor) = ISLET_TEMPLE;
            let room = pin
                .qualified_room()
                .bundle_view(
                    cells.clone(),
                    pin.frame_binding().digest(),
                    map.map_revision_digest(),
                    NativeEntryStart { x, y, floor },
                )
                .ok_or("qualified Newhaven movement room")?;
            let channel_pin = ChannelContentPin::from_activation(
                world,
                pin.activation_sequence(),
                pin.identity().server_artifact_digest(),
                pin.identity().client_artifact_digest(),
                pin.frame_binding().digest(),
                map.map_revision_digest(),
                ISLET_TEMPLE,
            );
            let deps = Dependencies::with_content(
                channel_pin,
                room,
                crate::spell::cast::v1_spell_book().map_err(debug)?,
            )?;
            let mut owner = deps.owner(&h, &authority);
            owner.active_generation = Some(active);
            owner.movement_cells = (&cells).into();
            let mut admitted = deps.admitted;
            Box::pin(owner.admit_progression_session(&mut admitted)).await;
            admit(&owner, &deps, &request).await?;
            let session = admitted.game_session_id;
            // Stand behind the forcefield while the stored progress is still on the islet.
            let (x, y, floor) = FORCEFIELD_ARRIVAL;
            {
                let mut runtime = deps.runtime.lock().await;
                let mut movement = runtime.borrow_movement_position();
                let mut at = movement.read(deps.actor).map_err(debug)?;
                while (at.position().x, at.position().y) != (x, y) {
                    let mut next = at.position();
                    if next.x < x {
                        next.x += 1;
                    } else {
                        next.y += 1;
                    }
                    at = movement.commit_cardinal(at, next).map_err(debug)?;
                }
            }
            let north_of_arrival = |steps| MovementLocalPosition {
                x,
                y: y - steps,
                floor,
            };
            let here = async || -> TestResult<MovementLocalPosition> {
                let runtime = deps.runtime.lock().await;
                Ok(runtime
                    .read_actor_position(deps.actor)
                    .map_err(debug)?
                    .position())
            };
            let step = || {
                detect_parked_command(owner.paced_step(deps.actor, session, StepDirection::North))
            };

            let held = fixture_checkout(h.root.checkout_semantic_pass())?;
            let parked = tokio::time::timeout(Duration::from_secs(5), step()).await?;
            assert!(parked.is_err(), "a busy holder must park: {parked:?}");
            assert_eq!(here().await?, north_of_arrival(0));
            assert!(owner.take_tutorial_notice(session).is_none());
            held.run(|_, _| Box::pin(async { Ok(()) })).await?;

            // The repeated step settles the forcefield and moves. The write drops what the
            // session knew, so the step after it reads the settled progress once more.
            for steps in 1..=2 {
                let (outcome, _) = step().await.map_err(debug)?;
                assert_eq!(outcome.disposition, StepDisposition::Moved);
                assert_eq!(here().await?, north_of_arrival(steps));
                assert!(owner.settle_step_publications(deps.actor, session).await);
            }
            let fence = owner
                .current_quest_fence(session)
                .await
                .map_err(debug)?
                .ok_or("gameplay fence")?;
            let stored = owner.tutorial_progress(fence).await.map_err(debug)?;
            assert_eq!(
                stored.map(|row| row.progress.step),
                Some(TutorialStep::Island)
            );

            // From here on a tutorial read would fail and refuse the step.
            sqlx::query("ALTER TABLE game_character_tutorial RENAME TO hidden_tutorial_progress")
                .execute(&h.pool)
                .await?;
            assert!(owner.tutorial_progress(fence).await.is_err());
            let (outcome, _) = step().await.map_err(debug)?;
            sqlx::query("ALTER TABLE hidden_tutorial_progress RENAME TO game_character_tutorial")
                .execute(&h.pool)
                .await?;
            assert_eq!(outcome.disposition, StepDisposition::Moved);
            assert_eq!(here().await?, north_of_arrival(3));
            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await?;
            println!("POSTGRES_CASE_COMPLETED {NAME}");
            Ok(())
        })
    })
}

fn scenario(lost_ack: bool, name: &'static str) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run(name, move || {
        run(async |admin| {
            let h = Harness::create_newhaven(admin, "tutorial_forcefield").await?;
            let recovery = if lost_ack {
                Some(RecoverySource::start(&h).await?)
            } else {
                None
            };
            let request = if recovery.is_some() {
                prepare_owned_session_request(&h).await?
            } else {
                prepare_current_session(&h).await?
            };
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let world = WorldId::decode(&id(42)).map_err(debug)?;
            let channel = ChannelId::decode(&id(43)).map_err(debug)?;
            let (controller, pin) =
                super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                    world,
                    "content-1",
                )?;
            publish_native_activation(&h, &pin).await?;
            let active = controller.active().ok_or("active generation")?;
            native_asset_revisions(&h, active).await?;
            let native_room = pin.qualified_room();
            let map = route_map(world, channel)?;
            let cells = map.movement_cells(native_room.movement_cells())?;
            let (x, y, floor) = ISLET_TEMPLE;
            let room = native_room
                .bundle_view(
                    cells.clone(),
                    pin.frame_binding().digest(),
                    map.map_revision_digest(),
                    NativeEntryStart { x, y, floor },
                )
                .ok_or("qualified Newhaven movement room")?;
            let channel_pin = ChannelContentPin::from_activation(
                world,
                pin.activation_sequence(),
                pin.identity().server_artifact_digest(),
                pin.identity().client_artifact_digest(),
                pin.frame_binding().digest(),
                map.map_revision_digest(),
                ISLET_TEMPLE,
            );
            let deps = Dependencies::with_content(
                channel_pin,
                room,
                crate::spell::cast::v1_spell_book().map_err(debug)?,
            )?;
            let mut owner = deps.owner(&h, &authority);
            owner.active_generation = Some(active);
            if let Some(recovery) = &recovery {
                owner.evidence = &recovery.evidence;
            }
            owner.movement_cells = (&cells).into();
            let mut admitted = deps.admitted;
            Box::pin(owner.admit_progression_session(&mut admitted)).await;
            admit(&owner, &deps, &request).await?;
            admitted.first_entry = FirstEntryOutcome::Positioned;
            let session = admitted.game_session_id;
            owner.states.command_ingress.admit(session);
            let fence = owner
                .current_quest_fence(session)
                .await
                .map_err(debug)?
                .ok_or("gameplay fence")?;
            admitted.item_fence = Some(fence.item_fence());
            const OFFERS: &[OfferedCapability] = &[
                OfferedCapability {
                    id: CAPABILITY_TUTORIAL_NOTICES_V1,
                    requires: &[],
                },
                OfferedCapability {
                    id: 504,
                    requires: &[CAPABILITY_TUTORIAL_NOTICES_V1],
                },
            ];
            admitted.continuity.selected_capabilities =
                SelectedCapabilities::select(OFFERS, &[CAPABILITY_TUTORIAL_NOTICES_V1, 504])
                    .ok_or("tutorial capabilities")?;
            owner.required_capabilities =
                crate::gameplay_transport::world_required_capabilities::BoundRequiredCapabilities::for_channel_boot(
                    &[], fence.runtime_scope, fence.scope_ownership_generation.get(), "policy-1", OFFERS,
                ).map_err(debug)?;
            let initial = owner
                .tutorial_progress(fence)
                .await
                .map_err(debug)?
                .ok_or("initial progress")?;
            assert_eq!(
                initial.progress,
                TutorialProgress {
                    step: TutorialStep::Islet,
                    hunting: false,
                    corruptor: false
                }
            );
            assert!(kit_receipts(&h).await?.is_empty());
            if !lost_ack {
                // Crystal 201189f8 movement_init_newhaven.lua:9-16.
                assert_eq!(
                    wire_step(&owner, &mut admitted, StepDirection::West).await?,
                    (
                        StepDisposition::Blocked,
                        vec![TutorialNotice::StatusText(
                            "I should not climb down again but rather venture forth.".into()
                        )]
                    )
                );
                assert_eq!(
                    owner.tutorial_progress(fence).await.map_err(debug)?,
                    Some(initial)
                );
            }
            for direction in [
                StepDirection::South,
                StepDirection::East,
                StepDirection::East,
                StepDirection::East,
            ] {
                assert_eq!(
                    wire_step(&owner, &mut admitted, direction).await?,
                    (StepDisposition::Moved, vec![])
                );
            }
            let forcefield_id = admitted.continuity.next_command_id;
            let before_lost_sequence = admitted.continuity.server_sequence;
            if lost_ack {
                let reply = FAIL_FRAME_WRITE
                    .scope(
                        is_command_result,
                        exchange_step(&owner, &mut admitted, forcefield_id, StepDirection::East),
                    )
                    .await?;
                assert_eq!(reply, (None, vec![]));
                assert_eq!(admitted.continuity.next_command_id, forcefield_id + 1);
            } else {
                assert_eq!(
                    wire_step(&owner, &mut admitted, StepDirection::East).await?,
                    (StepDisposition::Moved, vec![TutorialNotice::Hint(2)])
                );
            }
            assert_at(&owner, admitted, LANDING).await?;
            let island = owner
                .tutorial_progress(fence)
                .await
                .map_err(debug)?
                .ok_or("island progress")?;
            assert_eq!(island.version, initial.version + 1);
            assert_eq!(
                island.progress,
                TutorialProgress {
                    step: TutorialStep::Island,
                    hunting: true,
                    corruptor: true
                }
            );
            assert!(
                kit_receipts(&h).await?.is_empty(),
                "the donor waits for a vocation"
            );
            if lost_ack {
                let generation = admitted.continuity.connection_generation;
                assert_eq!(
                    owner.lose_control(admitted, Duration::ZERO, None).await,
                    ControlLossResult::Recorded
                );
                let token = RecoverySource::token(2)?;
                admitted = owner
                    .resume(ResumeAttempt {
                        game_session_id: session,
                        recovery_material: token.as_bytes(),
                        transport: AuthenticatedTransportRefV1::decode(&[2; 16]).map_err(debug)?,
                        last_applied_server_sequence: before_lost_sequence,
                        supported_capabilities: &[CAPABILITY_TUTORIAL_NOTICES_V1, 504],
                    })
                    .await
                    .map_err(debug)?;
                assert_eq!(admitted.continuity.connection_generation, generation + 1);
                assert_eq!(admitted.continuity.next_command_id, forcefield_id + 1);
                assert_eq!(
                    exchange_step(&owner, &mut admitted, forcefield_id, StepDirection::East)
                        .await?,
                    (Some(StepDisposition::Moved), vec![])
                );
                assert_at(&owner, admitted, LANDING).await?;
                let current = owner
                    .current_quest_fence(session)
                    .await
                    .map_err(debug)?
                    .ok_or("resumed fence")?;
                assert_ne!(current.connection_generation, fence.connection_generation);
                assert!(
                    owner
                        .tutorial_event(
                            fence,
                            oteryn_gameplay_quests::tutorial::TutorialEvent::Departure
                        )
                        .await
                        .is_err(),
                    "obsolete generation must not clear the island milestone"
                );
                assert_eq!(
                    owner.tutorial_progress(current).await.map_err(debug)?,
                    Some(island)
                );
                assert_eq!(
                    wire_step(&owner, &mut admitted, StepDirection::North).await?,
                    (StepDisposition::Moved, vec![]),
                    "a new STEP must not publish a stale forcefield hint"
                );
            }
            // Crystal 201189f8 data-global/lib/others/newhaven.lua:98-142 records the once-only kit.
            let command_id = admitted.continuity.next_command_id;
            let (status, _) = super::cyclopedia_fixtures::support::exchange(
                &owner,
                &mut admitted,
                command_id,
                oteryn_protocol_oteryn::tutorial_vocation::COMMAND_TYPE_TUTORIAL_VOCATION,
                &[1],
            )
            .await?;
            assert_eq!(status, CommandStatus::Accepted);
            let granted = kit_receipts(&h).await?;
            // The knight entries in Crystal's newhaven.lua:60-77 are present once each.
            assert_eq!(
                granted
                    .iter()
                    .map(|(id, amount)| (id.as_str(), *amount))
                    .collect::<Vec<_>>(),
                [
                    ("oteryn:item.tibia.i266", 10),
                    ("oteryn:item.tibia.i268", 2),
                    ("oteryn:item.tibia.i3031", 50),
                    ("oteryn:item.tibia.i3272", 1),
                    ("oteryn:item.tibia.i3355", 1),
                    ("oteryn:item.tibia.i34017", 1),
                    ("oteryn:item.tibia.i3412", 1),
                    ("oteryn:item.tibia.i3552", 1),
                    ("oteryn:item.tibia.i3559", 1),
                    ("oteryn:item.tibia.i3561", 1),
                    ("oteryn:item.tibia.i3578", 1),
                ]
            );
            place_at_hunting_approach(&deps).await?;
            let fence = owner
                .current_quest_fence(session)
                .await
                .map_err(debug)?
                .ok_or("current fence")?;
            assert_eq!(
                wire_step(&owner, &mut admitted, StepDirection::North).await?,
                (StepDisposition::Moved, vec![TutorialNotice::Hint(3)])
            );
            assert_at(&owner, admitted, HUNTING_WEST).await?;
            let hunted = owner
                .tutorial_progress(fence)
                .await
                .map_err(debug)?
                .ok_or("hunting progress")?;
            assert_eq!(hunted.version, island.version + 1);
            assert_eq!(
                hunted.progress,
                TutorialProgress {
                    hunting: false,
                    ..island.progress
                }
            );
            assert_eq!(
                wire_step(&owner, &mut admitted, StepDirection::East).await?,
                (StepDisposition::Moved, vec![])
            );
            assert_at(&owner, admitted, HUNTING_EAST).await?;
            assert_eq!(
                owner.tutorial_progress(fence).await.map_err(debug)?,
                Some(hunted)
            );
            assert_eq!(kit_receipts(&h).await?, granted);
            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await?;
            println!("POSTGRES_CASE_COMPLETED {name}");
            Ok(())
        })
    })
}

async fn kit_receipts(h: &Harness) -> TestResult<Vec<(String, i64)>> {
    Ok(sqlx::query_as("SELECT definition_production_key,quantity FROM game_character_starter_grants WHERE character_id=encode($1,'hex')::uuid AND kit_destination>0 ORDER BY definition_production_key LIMIT 20")
        .bind(id(41).as_slice()).fetch_all(&h.pool).await?)
}

async fn place_at_hunting_approach(deps: &Dependencies) -> TestResult {
    // Skip the intervening walk. The two hunting tiles are still entered by wire STEP.
    let mut runtime = deps.runtime.lock().await;
    let mut movement = runtime.borrow_movement_position();
    let mut at = movement.read(deps.actor).map_err(debug)?;
    let (x, y) = HUNTING_WEST;
    for y in (i32::from(y) + 1..at.position().y).rev() {
        at = movement
            .commit_cardinal(at, MovementLocalPosition { y, ..at.position() })
            .map_err(debug)?;
    }
    for x in at.position().x + 1..=i32::from(x) {
        at = movement
            .commit_cardinal(at, MovementLocalPosition { x, ..at.position() })
            .map_err(debug)?;
    }
    Ok(())
}

async fn assert_at(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    (x, y): (u16, u16),
) -> TestResult {
    let at = owner
        .observe(admitted.runtime_actor.ok_or("actor")?)
        .await
        .ok_or("position")?
        .actor_position;
    assert_eq!((at.x, at.y, at.floor), (i32::from(x), i32::from(y), 7));
    Ok(())
}

async fn wire_step(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    direction: StepDirection,
) -> TestResult<(StepDisposition, Vec<TutorialNotice>)> {
    let command_id = admitted.continuity.next_command_id;
    let (disposition, notices) = exchange_step(owner, admitted, command_id, direction).await?;
    Ok((disposition.ok_or("missing STEP reply")?, notices))
}

fn is_command_result(frame: &[u8]) -> bool {
    oteryn_protocol_oteryn::decode_wire_envelope(frame)
        .is_ok_and(|envelope| envelope.message_type() == MessageType::CommandResult)
}

async fn exchange_step(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    command_id: u64,
    direction: StepDirection,
) -> TestResult<(Option<StepDisposition>, Vec<TutorialNotice>)> {
    let expected_status = if command_id < admitted.continuity.next_command_id {
        CommandStatus::DuplicateReplay
    } else {
        CommandStatus::Accepted
    };
    let frame = oteryn_protocol_oteryn::encode_client_command_for_session(
        admitted.continuity.connection_generation,
        &ClientCommandValue {
            command_id,
            command_type: world_spatial::COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
            payload: &world_spatial::encode_step_intent(direction),
        },
        admitted.game_session_id.as_bytes(),
    )
    .map_err(debug)?;
    let (mut server, mut client) = tokio::io::duplex(1 << 21);
    write_frame(&mut client, &frame).await?;
    let serve = async {
        let end = super::quest_world_callbacks_fixtures::boxed_quest_connection(
            &mut server,
            *admitted,
            owner,
        )
        .await;
        drop(server);
        let ConnectionEnd::AdmittedThenDisconnected(next) = end else {
            return Err(format!("STEP connection ended: {end:?}").into());
        };
        Ok::<_, Box<dyn std::error::Error>>(next)
    };
    let receive = async {
        let mut result = None;
        let mut notices = Vec::new();
        loop {
            let frame = match read_frame(&mut client).await {
                Ok(frame) => frame,
                Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => break,
                Err(error) => return Err(error.into()),
            };
            let envelope = oteryn_protocol_oteryn::decode_wire_envelope(&frame).map_err(debug)?;
            match envelope.message_type() {
                MessageType::CommandResult => {
                    let reply = oteryn_protocol_oteryn::decode_command_result(envelope.payload())
                        .map_err(debug)?;
                    assert_eq!(reply.command_id, command_id);
                    assert_eq!(reply.status, expected_status);
                    assert!(
                        result
                            .replace(
                                world_spatial::decode_step_result(reply.payload).map_err(debug)?
                            )
                            .is_none()
                    );
                    client.shutdown().await?;
                }
                MessageType::StateDelta => {
                    let delta = oteryn_protocol_oteryn::decode_state_delta(envelope.payload())
                        .map_err(debug)?;
                    if delta.domain_id == STATE_DOMAIN_TUTORIAL_NOTICES {
                        assert!(result.is_some(), "tutorial notice preceded its STEP");
                        notices.push(decode_tutorial_notice(delta.payload).map_err(debug)?);
                    }
                }
                MessageType::ProtocolError => return Err("STEP produced a protocol error".into()),
                _ => {}
            }
        }
        Ok::<_, Box<dyn std::error::Error>>((result, notices))
    };
    let (next, reply) = tokio::time::timeout(Duration::from_secs(10), async {
        tokio::try_join!(serve, receive)
    })
    .await??;
    *admitted = next;
    Ok(reply)
}

fn route_map(world: WorldId, channel: ChannelId) -> TestResult<BundleWorld> {
    // Re-key the existing qualified teleport fixture to the donor's Newhaven coordinates.
    use crate::map::boot::tests::{floor_items, teleport_bundle};
    let (bytes, mut pins) = teleport_bundle();
    let mut manifest = bundle::read(&bytes)?.manifest;
    let portal = manifest
        .palette
        .iter()
        .position(|entry| entry.key == "oteryn:item.tibia.i37001")
        .ok_or("forcefield fixture definition")?;
    manifest.world = bundle::Extent {
        min_x: u16::try_from(ISLET_TEMPLE.0)?,
        min_y: HUNTING_WEST.1,
        max_x: HUNTING_EAST.0 + 1,
        max_y: LANDING.1 + 1,
        floors: vec![-7],
    };
    let start = (
        u16::try_from(ISLET_TEMPLE.0)?,
        u16::try_from(ISLET_TEMPLE.1)?,
    );
    let mut path = vec![start, LANDING, HUNTING_WEST, HUNTING_EAST];
    path.extend((start.0..=FORCEFIELD.0).map(|x| (x, FORCEFIELD.1)));
    path.extend((HUNTING_WEST.1 + 1..LANDING.1).map(|y| (LANDING.0, y)));
    path.extend((LANDING.0 + 1..=HUNTING_WEST.0).map(|x| (x, HUNTING_WEST.1 + 1)));
    let mut sectors: BTreeMap<_, Vec<_>> = BTreeMap::new();
    for (x, y) in path {
        let mut items = vec![sector::Item {
            palette: 0,
            depth: 0,
            attrs: Default::default(),
        }];
        if (x, y) == FORCEFIELD {
            items.push(sector::Item {
                palette: u32::try_from(portal)?,
                depth: 0,
                attrs: sector::Attrs {
                    teleport: Some((LANDING.0, LANDING.1, (-7i8).to_ne_bytes()[0])),
                    ..Default::default()
                },
            });
        }
        sectors
            .entry((x / 32, y / 32))
            .or_default()
            .push(sector::Tile {
                x,
                y,
                items,
                flags: 0,
                house: 0,
                zones: Vec::new(),
            });
    }
    let mut sectors = sectors
        .into_iter()
        .map(|((sx, sy), mut tiles)| {
            tiles.sort_by_key(|tile| (tile.y, tile.x));
            bundle::Sector {
                floor: -7,
                sx,
                sy,
                tiles,
            }
        })
        .collect::<Vec<_>>();
    sectors.sort_by_key(bundle::order);
    let bytes = oteryn_world_bundle::writer::write(&manifest, &sectors, &Default::default())?;
    pins.digest = bundle::read(&bytes)?.digest;
    let base = crate::map::load(&bytes, &pins).map_err(debug)?;
    crate::map::boot::boot(
        &bytes,
        &BootPins {
            map_revision: map_revision(&base),
            bundle: pins,
            start: TilePos {
                x: start.0,
                y: start.1,
                floor: -7,
            },
        },
        world,
        channel,
        floor_items,
    )
    .map_err(debug)
}
