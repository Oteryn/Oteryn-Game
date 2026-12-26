//! FLOOR-EXHAUST-1: actual session, paced STEP and spell dispatch with routed PostgreSQL.
use super::fixture::{Harness, debug, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::content::qualify_native_entry_room;
use crate::foundation::MovementLocalPosition;
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use crate::map::boot::tests::{floor_bundle, floor_items, floor_pins, teleport_bundle};
use oteryn_gameplay_content::content::channel_content_pin::ChannelContentPin;
use oteryn_gameplay_spell_rules::cast::{STAIRHOP_COOLDOWN_KEY, STAIRHOP_MICROS};
use oteryn_protocol_oteryn::actor_spell::{SpellCastDisposition, SpellCastIntent, SpellTarget};
use oteryn_protocol_oteryn::world_spatial::{StepDirection, StepDisposition};
use std::num::NonZeroU32;
use std::sync::atomic::Ordering;

/// The composed session scenario outgrows the default test thread stack.
const SCENARIO_STACK_BYTES: usize = 64 << 20;

#[test]
fn floor_exhaust_postgres_real_session_step_then_aggressive_cast() -> TestResult {
    std::thread::Builder::new()
        .name("floor-exhaust-postgres".into())
        .stack_size(SCENARIO_STACK_BYTES)
        .spawn(|| scenario(false, false).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "floor exhaust scenario thread panicked")?
        .map_err(Into::into)
}

#[test]
fn floor_exhaust_postgres_same_floor_teleport_uses_commit_time() -> TestResult {
    super::item_look_fixtures::large_stack(|| scenario(true, false))
}

#[test]
fn bundle_step_postgres_logs_stale_origin_after_releasing_the_runtime() -> TestResult {
    super::item_look_fixtures::large_stack(|| scenario(false, true))
}

/// The shared fixture lands its teleport in a protection zone, where the cast owner answers
/// `Rejected` before it reads the exhaust.
fn unprotected_teleport_bundle() -> TestResult<(Vec<u8>, crate::map::BundlePins)> {
    let (bytes, mut pins) = teleport_bundle();
    let mut parsed = oteryn_world_bundle::bundle::read(&bytes)?;
    parsed
        .sectors
        .iter_mut()
        .flat_map(|sector| &mut sector.tiles)
        .find(|tile| (tile.x, tile.y) == (5, 1))
        .ok_or("teleport destination")?
        .flags = 0;
    let bytes =
        oteryn_world_bundle::writer::write(&parsed.manifest, &parsed.sectors, &Default::default())?;
    pins.digest = oteryn_world_bundle::bundle::read(&bytes)?.digest;
    Ok((bytes, pins))
}

fn scenario(teleport: bool, stale_origin: bool) -> TestResult {
    run(async move |admin| {
        let h = Harness::create_with_admission_seed(admin, "floor_exhaust", true, false).await?;
        eprintln!("POSTGRES_STARTED FLOOR-EXHAUST-1");
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let initial = Dependencies::new()?;
        let world = initial.admitted.world_id;
        let channel = initial.admitted.channel_id;
        let room = qualify_native_entry_room(world).map_err(debug)?;
        let (bytes, load) = if teleport { unprotected_teleport_bundle()? } else { floor_bundle() };
        let bundle = crate::map::boot::boot(&bytes, &floor_pins(load), world, channel, floor_items)
            .map_err(debug)?;
        let cells = bundle
            .movement_cells(room.movement_cells())
            .map_err(debug)?;
        let pin = ChannelContentPin::from_activation(
            world,
            1,
            room.compiled().server_digest(),
            room.compiled().client_digest(),
            bundle.frame_binding_digest(world),
            bundle.map_revision_digest(),
            (0, 0, 8),
        );
        let spell = oteryn_gameplay_content::content::spell_data::authoring::spell_from_bundle(
            &serde_json::from_str(include_str!("../../../../../../tools/content-schema/spell-authoring/samples/starter-bundles/instant-energy_strike/spell.json"))?,
            &serde_json::from_str(include_str!("../../../../../../tools/content-schema/spell-authoring/samples/starter-bundles/instant-energy_strike/dependencies.json"))?,
        ).map_err(debug)?;
        assert!(spell.aggressive);
        let deps = Dependencies::with_content(
            pin,
            room,
            crate::spell::SpellBook::new(vec![spell]).map_err(debug)?,
        )?;
        let mut owner = deps.owner(&h, &authority);
        owner.movement_cells = (&cells).into();
        owner.states.test_owner_time.store(1, Ordering::Relaxed);
        deps.bind_current_lease(&owner).await?;
        {
            let mut runtime = deps.runtime.lock().await;
            runtime
                .initialize_first_entry_position(deps.actor)
                .map_err(debug)?;
            let mut states = owner.states.spell_states.lock().await;
            states
                .initialize(
                    &runtime,
                    deps.actor,
                    deps.admitted.game_session_id,
                    crate::spell::cast::CharacterCastFacts {
                        level: 100,
                        magic_level: 50,
                        ..crate::gameplay_transport::actor_spell::tests::FACTS
                    },
                    (0, 0),
                    owner.owner_now(),
                )
                .ok_or("spell state")?;
        }
        let session = deps.admitted.game_session_id;
        if stale_origin {
            stale_origin_step(&owner, deps.actor, session).await?;
            drop(owner);
            drop(authority);
            drop(seal);
            return h.cleanup().await;
        }
        let intent = SpellCastIntent {
            spell: NonZeroU32::new(1).ok_or("index")?,
            target: SpellTarget::None,
            aim_at_target: false,
        };
        // This gameplay fixture has no activated combat route. Record its ordinary dispatcher
        // refusal so the post-window assertion tests the same production entry point.
        let baseline = owner
            .cast_spell_completion(deps.actor, session, 1, intent)
            .await
            .ok_or("baseline cast completion")?;
        assert_eq!(baseline.disposition, SpellCastDisposition::Rejected);
        let before = owner.observe_vitals(deps.actor, session).await;
        let commit_at = 300_000;
        owner.states.test_step_commit_time.store(commit_at + 1, Ordering::Relaxed);
        let (direction, destination) = if teleport {
            (StepDirection::South, MovementLocalPosition { x: 5, y: 1, floor: 8 })
        } else {
            (StepDirection::East, MovementLocalPosition { x: 2, y: 0, floor: 7 })
        };
        let (step, _) = owner.paced_step(deps.actor, session, direction).await;
        assert_eq!(step.disposition, StepDisposition::Moved);
        assert_eq!(
            deps.runtime
                .lock()
                .await
                .read_actor_position(deps.actor)
                .map_err(debug)?
                .position(),
            destination
        );
        let deadline = commit_at + STAIRHOP_MICROS;
        // The clock override stores owner time plus one.
        owner.states.test_owner_time.store(deadline, Ordering::Relaxed);
        assert_eq!(
            owner
                .cast_spell_completion(deps.actor, session, 2, intent)
                .await
                .ok_or("cast completion")?
                .disposition,
            SpellCastDisposition::CoolingDown
        );
        assert_eq!(
            owner.observe_vitals(deps.actor, session).await,
            before,
            "refusal spends nothing"
        );
        owner.states.test_owner_time.store(deadline + 1, Ordering::Relaxed);
        assert_eq!(
            owner
                .cast_spell_completion(deps.actor, session, 3, intent)
                .await
                .ok_or("post-window cast completion")?
                .disposition,
            baseline.disposition
        );
        // The legacy cast owner also reaches its ordinary target requirement after expiry.
        assert_eq!(
            owner
                .cast_spell(deps.actor, session, 4, intent)
                .await
                .disposition,
            SpellCastDisposition::TargetRequired
        );
        {
            let runtime = deps.runtime.lock().await;
            let states = owner.states.spell_states.lock().await;
            assert!(
                states
                    .get(&runtime, deps.actor, session)
                    .ok_or("state")?
                    .cooldowns
                    .group_ready_at(STAIRHOP_COOLDOWN_KEY)
                    .is_some_and(|until| until <= owner.owner_now())
            );
        }
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}

#[test]
fn floor_exhaust_postgres_walking_out_of_pz_allows_target_selection() -> TestResult {
    super::item_look_fixtures::large_stack(|| pz_exit_scenario(PzExit::TargetSelection))
}

#[test]
fn floor_exhaust_postgres_pz_exit_onto_blocked_teleport_starts_exhaust() -> TestResult {
    super::item_look_fixtures::large_stack(|| pz_exit_scenario(PzExit::BlockedTeleport))
}

#[test]
fn floor_exhaust_postgres_pz_exit_uses_commit_time() -> TestResult {
    super::item_look_fixtures::large_stack(|| pz_exit_scenario(PzExit::CommitTime))
}

#[test]
fn floor_exhaust_postgres_rune_slot_condition_precedes_cooldown_and_target() -> TestResult {
    super::item_look_fixtures::large_stack(|| {
        run(async |admin| {
            super::rune_use_bridge_fixtures::run_case(
                admin,
                super::rune_use_bridge_fixtures::Case::RuntimeCondition,
            )
            .await
        })
    })
}

#[derive(Clone, Copy)]
enum PzExit {
    TargetSelection,
    BlockedTeleport,
    CommitTime,
}

fn pz_exit_scenario(case: PzExit) -> TestResult {
    use crate::content::NativeEntryStart;
    use crate::content::native_gameplay::test_support::activated_with_loot_tables;
    use oteryn_protocol_oteryn::attack::AttackIntentDisposition;
    use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
    use std::sync::atomic::Ordering;

    use oteryn_gameplay_spell_rules::cast::STAIRHOP_MICROS;

    run(async move |admin| {
        let h = Harness::create_with_admission_seed(admin, "pz_exit", true, false).await?;
        eprintln!("POSTGRES_STARTED PZ exit target selection");
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let initial = Dependencies::new()?;
        let world = initial.admitted.world_id;
        let channel = initial.admitted.channel_id;
        let (controller, activation) = activated_with_loot_tables(world, None);
        let active = controller.active().ok_or("active generation")?;
        let native = active.native_gameplay().ok_or("native gameplay")?;
        let room = activation.qualified_room();
        let (bytes, load) = crate::map::boot::tests::teleport_bundle();
        let bundle = crate::map::boot::boot(&bytes, &floor_pins(load), world, channel, floor_items)
            .map_err(debug)?;
        let cells = bundle
            .movement_cells(room.movement_cells())
            .map_err(debug)?;
        let start = NativeEntryStart {
            x: 5,
            y: 1,
            floor: 8,
        };
        let combat_room = room
            .bundle_view(
                cells.clone(),
                bundle.frame_binding_digest(world),
                bundle.map_revision_digest(),
                start,
            )
            .ok_or("bundle combat view")?;
        let pin = ChannelContentPin::from_activation(
            world,
            1,
            active.identity().server_artifact_digest(),
            active.identity().client_artifact_digest(),
            bundle.frame_binding_digest(world),
            bundle.map_revision_digest(),
            (start.x, start.y, start.floor),
        );
        let mut deps = Dependencies::with_content_and_capacity(
            pin,
            room.clone(),
            native.spell_book().clone(),
            4,
        )?;
        deps.combat_room = Some(combat_room);
        let mut owner = deps.owner(&h, &authority);
        owner.movement_cells = (&cells).into();
        owner.states.test_owner_time.store(1, Ordering::Relaxed);
        deps.bind_current_lease(&owner).await?;
        let (actor, session) = (deps.actor, deps.admitted.game_session_id);
        let target = {
            let mut runtime = deps.runtime.lock().await;
            runtime
                .initialize_first_entry_position(actor)
                .map_err(debug)?;
            runtime
                .install_companion_policies(native.policies().clone())
                .map_err(debug)?;
            let rat_key = "oteryn:creature.rat";
            let health = u64::try_from(
                runtime
                    .companion_policy(rat_key)
                    .map_err(debug)?
                    .maximum_health,
            )?;
            runtime
                .realize_activation_spawns(vec![(
                    vec![(4, 0, start.floor)],
                    60_000,
                    0,
                    rat_key.into(),
                    health,
                )])
                .map_err(debug)?;
            let visible = runtime.visible_entities();
            let rat = visible.creatures.first().ok_or("rat")?;
            owner
                .states
                .spell_states
                .lock()
                .await
                .initialize(
                    &runtime,
                    actor,
                    session,
                    crate::gameplay_transport::actor_spell::tests::FACTS,
                    (0, 0),
                    owner.owner_now(),
                )
                .ok_or("spell state")?;
            EntityRef {
                identity: rat.actor.placement_identity(),
                generation: rat.generation,
            }
        };
        let commit_at = if matches!(case, PzExit::CommitTime) {
            // Supply the earlier preflight time to the same caller used by STEP.
            let permit = owner.optional_spell_lane_permit().await.ok_or("spell lane")?;
            let mut turn = Some(crate::gameplay_transport::actor_spell::field_step_ingress::FieldStepTurn {
                permit,
                runtime: owner.runtime.lock().await,
                states: owner.states.spell_states.lock().await,
                objects: Some(owner.door.lock().await),
            });
            let commit_at = STAIRHOP_MICROS - 1;
            owner
                .states
                .test_owner_time
                .store(commit_at + 1, Ordering::Relaxed);
            owner
                .step_with_field_ingress(
                    &mut turn,
                    Err(crate::gameplay_transport::connection::AdmissionRefusal::Rejected),
                    actor,
                    session,
                    0,
                    crate::movement::CardinalStep::North,
                    &std::collections::BTreeSet::new(),
                    None,
                    None,
                )
                .await
                .map_err(debug)?;
            commit_at
        } else {
            let direction = if matches!(case, PzExit::BlockedTeleport) {
                StepDirection::West
            } else {
                StepDirection::North
            };
            let (step, _) = owner.paced_step(actor, session, direction).await;
            assert_eq!(step.disposition, StepDisposition::Moved);
            0
        };
        if matches!(case, PzExit::TargetSelection) {
            assert_eq!(
                owner.attack_target(actor, session, 1, Some(target)).await,
                AttackIntentDisposition::Ok,
                "a legal target can be selected during PZ exit exhaust",
            );
        } else {
            let (index, _) = deps
                .spells
                .spells
                .iter()
                .enumerate()
                .find(|(_, spell)| spell.key == "candidate:spell/energy_strike" && spell.aggressive)
                .ok_or("aggressive instant")?;
            let intent = SpellCastIntent {
                spell: NonZeroU32::new(u32::try_from(index + 1)?).ok_or("index")?,
                target: SpellTarget::None,
                aim_at_target: false,
            };
            let deadline = commit_at + STAIRHOP_MICROS;
            owner
                .states
                .test_owner_time
                .store(deadline, Ordering::Relaxed);
            assert_eq!(
                owner
                    .cast_spell_completion(actor, session, 1, intent)
                    .await
                    .ok_or("cast before the deadline")?
                    .disposition,
                SpellCastDisposition::CoolingDown,
            );
            owner
                .states
                .test_owner_time
                .store(deadline + 1, Ordering::Relaxed);
            assert_ne!(
                owner
                    .cast_spell_completion(actor, session, 2, intent)
                    .await
                    .ok_or("cast at the deadline")?
                    .disposition,
                SpellCastDisposition::CoolingDown,
            );
        }
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}

async fn stale_origin_step(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    actor: crate::foundation::ExactActorRef,
    session: crate::foundation::GameSessionId,
) -> TestResult {
    use crate::gameplay_transport::paced_movement::STEP_PREFLIGHT_BARRIER;
    use std::future::{Future, poll_fn};
    use std::sync::Arc;
    use tokio::sync::Notify;

    let expected = owner
        .runtime
        .lock()
        .await
        .borrow_movement_position()
        .read(actor)
        .map_err(debug)?;
    let barrier = Arc::new((Notify::new(), Notify::new()));
    let step = STEP_PREFLIGHT_BARRIER.scope(
        Arc::clone(&barrier),
        owner.ordinary_paced_step(actor, session, StepDirection::East, Some(expected), None),
    );
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        tokio::pin!(step);
        tokio::select! {
            () = barrier.0.notified() => {}
            result = &mut step => return Err(format!("bundle STEP never detached: {result:?}").into()),
        }
        let mut runtime = owner.runtime.lock().await;
        let from = runtime.read_actor_position(actor).map_err(debug)?;
        let mut destination = from.position();
        destination.x += 1;
        runtime.borrow_movement_position().commit_cardinal(from, destination).map_err(debug)?;
        drop(runtime);
        barrier.1.notify_one();

        let mut events = Vec::new();
        let (result, delay) = poll_fn(|cx| {
            let mut result = std::task::Poll::Pending;
            events.extend(oteryn_error_codes::capture(|| {
                result = step.as_mut().poll(cx);
            }));
            result
        }).await;
        assert_eq!(result.disposition, StepDisposition::Rejected);
        assert!(delay.is_none());
        assert!(events.iter().any(|line| line.contains("event=step_rejected_stale_position")));
        assert_eq!(owner.runtime.lock().await.read_actor_position(actor).map_err(debug)?.position(), destination);
        Ok::<_, Box<dyn std::error::Error>>(())
    }).await?
}
