//! M10 trap transitions through the production paced STEP route.
use super::autowalk_fixtures::at;
use super::creature_push_fixtures::spawn;
use super::death_ml_loss_composed_fixtures::production_generation_with_pin;
use super::e2e_mkt_rows::record_activation;
use super::fixture::{Harness, debug, id, run};
use super::quest_world_callbacks_fixtures::{callback, world_with_objects};
use super::{Dependencies, TestResult, prepare_current_session, reset};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::ChannelContentPin;
use crate::gameplay_transport::connection::regression_routed_step;
use crate::map::overlay::TilePos;
use crate::map::view::compose_tile;
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_protocol_oteryn::world_spatial::{StepDirection, StepDisposition};
use std::sync::atomic::Ordering::Relaxed;

#[derive(Clone, Copy)]
enum Case {
    OpenPvp,
    OptionalPvp,
    Occupied,
    Interrupted,
    StaleGeneration,
    Decay,
}

// Crystal 201189f8 data/scripts/movements/trap.lua:1-8,23-44,59-69.
// The jaw stays closed on StepOut. A player never triggers the magic wolf trap.
const TRAPS: [(u16, u16, u16, u32, u32); 6] = [
    (2145, 2146, 2145, 50, 100),
    (2147, 2148, 2147, 50, 100),
    (3482, 3481, 3481, 15, 30),
    (3944, 3945, 3944, 15, 30),
    (44529, 44530, 44529, 50, 100),
    (12368, 12368, 12368, 0, 0),
];

#[test]
fn m10_traps_apply_crystal_damage_ranges_and_item_transitions() -> TestResult {
    on_thread(
        Case::OpenPvp,
        "m10_traps_apply_crystal_damage_ranges_and_item_transitions",
    )
}

#[test]
fn m10_traps_optional_pvp_jaw_allows_crossing_without_damage_or_transform() -> TestResult {
    on_thread(
        Case::OptionalPvp,
        "m10_traps_optional_pvp_jaw_allows_crossing_without_damage_or_transform",
    )
}

#[test]
fn m10_traps_occupied_destination_preserves_actor_health_and_open_trap() -> TestResult {
    on_thread(
        Case::Occupied,
        "m10_traps_occupied_destination_preserves_actor_health_and_open_trap",
    )
}

#[test]
fn m10_traps_recover_interrupted_step_publication_without_a_second_hit() -> TestResult {
    on_thread(
        Case::Interrupted,
        "m10_traps_recover_interrupted_step_publication_without_a_second_hit",
    )
}

#[test]
fn m10_traps_discard_a_previous_generation_pending_callback() -> TestResult {
    on_thread(
        Case::StaleGeneration,
        "m10_traps_discard_a_previous_generation_pending_callback",
    )
}

#[test]
fn m10_traps_timed_blades_and_spikes_cycle_at_crystal_deadlines() -> TestResult {
    on_thread(
        Case::Decay,
        "m10_traps_timed_blades_and_spikes_cycle_at_crystal_deadlines",
    )
}

fn on_thread(case: Case, name: &str) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            run(async |admin| scenario(admin, case).await).map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "M10 trap PostgreSQL thread panicked")??;
    eprintln!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}

async fn scenario(admin: String, case: Case) -> TestResult {
    reset();
    let tag = match case {
        Case::OpenPvp => "m10_traps_open",
        Case::OptionalPvp => "m10_traps_optional",
        Case::Occupied => "m10_traps_occupied",
        Case::Interrupted => "m10_traps_interrupted",
        Case::StaleGeneration => "m10_traps_stale",
        Case::Decay => "m10_traps_decay",
    };
    let harness = Harness::create_with_admission_seed(admin, tag, true, false).await?;
    prepare_current_session(&harness).await?;
    sqlx::query(
        "INSERT INTO game_character_equipment_state(character_id, revision) \
         VALUES (encode($1,'hex')::uuid, 1) ON CONFLICT DO NOTHING",
    )
    .bind(id(41).as_slice())
    .execute(&harness.pool)
    .await?;
    let seal = harness.recovery.seal_current().map_err(debug)?;
    let authority = harness
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = Dependencies::new()?.admitted.world_id;
    let (controller, pin) = production_generation_with_pin(world, "content-1")?;
    let active = controller.active().ok_or("active content")?;
    let trigger = Position {
        x: 4,
        y: 2,
        floor: -7,
    };
    let objects = TRAPS
        .iter()
        .enumerate()
        .map(|(offset, &(id, ..))| {
            Ok((
                Position {
                    x: trigger.x + u16::try_from(offset)?,
                    ..trigger
                },
                id,
            ))
        })
        .collect::<TestResult<Vec<_>>>()?;
    let closed: Vec<_> = TRAPS.iter().map(|&(_, id, ..)| id).collect();
    // Reuse the corridor shape without installing the shortcut's StepIn trigger.
    let mut corridor = callback("liquid-black-shortcut")?;
    corridor.selector.action = None;
    corridor.teleport = None;
    let map = world_with_objects(&corridor, trigger, &objects, &closed)?;
    let start = at(i32::from(trigger.x) - 1, i32::from(trigger.y));
    let channel_pin = ChannelContentPin::from_activation(
        world,
        pin.activation_sequence(),
        pin.identity().server_artifact_digest(),
        pin.identity().client_artifact_digest(),
        map.frame_binding_digest(world),
        map.map_revision_digest(),
        (start.x, start.y, start.floor),
    );
    record_activation(&harness, &channel_pin).await?;
    sqlx::query("INSERT INTO game_control_field_policy_grants VALUES (session_user, encode($1,'hex')::uuid, 'policy-1')")
        .bind(id(42).as_slice()).execute(&harness.pool).await?;
    sqlx::query(
        "INSERT INTO game_spell_field_world_policies          (world_id, world_policy_revision, world_type, protection_level, in_fight_ms,           source_pin, control_role, decision_identity)          VALUES (encode($1,'hex')::uuid, 'policy-1', $2, 8, 60000,          '99902524e052f37574194466c2949c576e4ab269', session_user, 'm10-traps')",
    )
    .bind(id(42).as_slice())
    .bind(if matches!(case, Case::OptionalPvp) { 1_i16 } else { 2_i16 })
    .execute(&harness.pool).await?;
    let mut deps = Dependencies::with_content(
        channel_pin,
        pin.qualified_room().clone(),
        crate::spell::cast::v1_spell_book().map_err(debug)?,
    )?;
    let cells = map
        .movement_cells(deps.room.movement_cells())
        .map_err(debug)?;
    deps.combat_room = Some(
        deps.room
            .bundle_view(
                cells.clone(),
                map.frame_binding_digest(world),
                map.map_revision_digest(),
                crate::content::NativeEntryStart {
                    x: start.x,
                    y: start.y,
                    floor: start.floor,
                },
            )
            .ok_or("qualified trap room")?,
    );
    let mut owner = deps.owner(&harness, &authority);
    owner.active_generation = Some(active);
    owner.movement_cells = (&cells).into();
    super::first_step_statics::load_first_step_statics(&owner)?;
    let actor = deps.actor;
    let session = deps.admitted.game_session_id;
    let (current, _) = FreshAdmissionStore::from_root(harness.root.clone())
        .current_session_at(session)
        .await?;
    {
        use crate::gameplay_transport::actor_spell::tests::FACTS;
        use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
        let mut runtime = owner.runtime.lock().await;
        runtime
            .initialize_first_entry_position(actor)
            .map_err(debug)?;
        runtime
            .bind_attacker_lease(actor, session, current.current_character_lease())
            .map_err(debug)?;
        active
            .native_gameplay()
            .ok_or("native trap content")?
            .install_companion_policies(&mut runtime)
            .map_err(debug)?;
        let mut states = owner.states.spell_states.lock().await;
        assert!(
            states
                .initialize(
                    &runtime,
                    actor,
                    session,
                    crate::spell::cast::CharacterCastFacts {
                        max_health: 1000,
                        ..FACTS
                    },
                    (0, 0),
                    owner.owner_now(),
                )
                .is_some()
        );
    }
    let health = async || -> TestResult<u32> {
        let runtime = owner.runtime.lock().await;
        let states = owner.states.spell_states.lock().await;
        Ok(states
            .get(&runtime, actor, session)
            .ok_or("trap player state")?
            .vitals()
            .health)
    };
    let tile_items = |position: Position| -> TestResult<Vec<u16>> {
        let bundle = owner.bundle_map().ok_or("trap bundle")?;
        let stack = compose_tile(
            &bundle.overlay,
            &bundle.facts,
            TilePos {
                x: position.x,
                y: position.y,
                floor: position.floor,
            },
        )
        .map_err(debug)?
        .ok_or("trap tile")?;
        Ok(stack
            .entries
            .iter()
            .map(|entry| entry.facts.appearance_id)
            .collect())
    };
    if matches!(case, Case::Occupied) {
        let before = health().await?;
        let original = tile_items(trigger)?;
        let blocker = spawn(
            &owner,
            "oteryn:creature.rat",
            at(i32::from(trigger.x), i32::from(trigger.y)),
        )
        .await?;
        let blocker_position = owner
            .runtime
            .lock()
            .await
            .read_actor_position(blocker)
            .map_err(debug)?;
        let refused =
            regression_routed_step(&owner, deps.admitted, actor, StepDirection::East).await?;
        assert_eq!(refused.disposition, StepDisposition::Blocked);
        assert_eq!(refused.moved_to, None);
        let runtime = owner.runtime.lock().await;
        assert_eq!(
            runtime
                .read_actor_position(actor)
                .map_err(debug)?
                .position(),
            start
        );
        assert_eq!(
            runtime.read_actor_position(blocker).map_err(debug)?,
            blocker_position
        );
        drop(runtime);
        assert_eq!(health().await?, before);
        assert_eq!(tile_items(trigger)?, original);
    } else if matches!(case, Case::Interrupted | Case::StaleGeneration) {
        use crate::gameplay_transport::paced_movement::{STEP_CALLBACK_BARRIER, StepCallback};
        use std::sync::Arc;
        use std::time::Duration;
        use tokio::sync::Notify;

        let before = health().await?;
        let barrier = Arc::new((Notify::new(), Notify::new()));
        {
            // RottenMovement is the first deferred phase after the local trap effect.
            // Drop the real STEP future here, before the transport can send its result.
            let stepped = STEP_CALLBACK_BARRIER.scope(
                (StepCallback::RottenMovement, Arc::clone(&barrier)),
                regression_routed_step(&owner, deps.admitted, actor, StepDirection::East),
            );
            tokio::pin!(stepped);
            tokio::select! {
                reached = tokio::time::timeout(Duration::from_secs(5), barrier.0.notified()) => reached?,
                outcome = &mut stepped => return Err(format!("STEP returned before its publication barrier: {outcome:?}").into()),
            }
        }
        let after = health().await?;
        let damage = before.checked_sub(after).ok_or("trap healed the player")?;
        assert!(
            (50..=100).contains(&damage),
            "one blade hit before acknowledgement"
        );
        let transformed = tile_items(trigger)?;
        assert!(transformed.contains(&2146));
        assert!(!transformed.contains(&2145));
        assert!(owner.states.step_publications.contains(actor, session));
        let committed = owner
            .runtime
            .lock()
            .await
            .read_actor_position(actor)
            .map_err(debug)?;
        assert_eq!(
            committed.position(),
            at(i32::from(trigger.x), i32::from(trigger.y))
        );
        let expected = if matches!(case, Case::StaleGeneration) {
            // This is the same owner publication used by a replacement transport.
            let generation = deps.admitted.continuity.connection_generation + 1;
            owner
                .states
                .spell_states
                .lock()
                .await
                .replace_cooldown_transport(actor, session, generation);
            None
        } else {
            Some(committed)
        };
        let recovered = owner
            .drain_step_publication(actor, session)
            .await
            .map_err(debug)?;
        assert_eq!(recovered, expected);
        assert_eq!(
            owner
                .drain_step_publication(actor, session)
                .await
                .map_err(debug)?,
            None
        );
        assert!(!owner.states.step_publications.contains(actor, session));
        assert_eq!(
            health().await?,
            after,
            "recovery must not apply trap damage again"
        );
        assert_eq!(tile_items(trigger)?, transformed);
    } else if matches!(case, Case::Decay) {
        let bundle = owner.bundle_map().ok_or("trap bundle")?;
        // Crystal 201189f8 data/items/items.xml:4473-4491,77102-77110
        // and src/game/game.cpp:3079,3144,13035. Transforming either
        // state starts its next decay, including the transform on expiry.
        for (case_index, (trap_index, duration)) in
            [(0, 10_000_000), (1, 4_000_000), (4, 10_000_000)]
                .into_iter()
                .enumerate()
        {
            let (position, open) = objects[trap_index];
            let (_, closed, ..) = TRAPS[trap_index];
            let at_origin = at(i32::from(position.x) - 1, i32::from(position.y));
            super::autowalk_fixtures::place(&owner, deps.admitted, at_origin).await?;
            let started = 10_000_000 + u64::try_from(case_index)? * 30_000_000;
            owner.states.test_owner_time.store(started + 1, Relaxed);
            let step =
                regression_routed_step(&owner, deps.admitted, actor, StepDirection::East).await?;
            assert_eq!(step.disposition, StepDisposition::Moved);
            assert!(tile_items(position)?.contains(&closed));
            bundle.facts.expire_movement_items(started + duration - 1);
            assert!(
                tile_items(position)?.contains(&closed),
                "trap {open} reopened early"
            );
            bundle.facts.expire_movement_items(started + duration);
            assert!(
                tile_items(position)?.contains(&open),
                "trap {closed} must decay to {open} at {duration} µs"
            );
            bundle
                .facts
                .expire_movement_items(started + 2 * duration - 1);
            assert!(
                tile_items(position)?.contains(&open),
                "trap {open} closed early"
            );
            bundle.facts.expire_movement_items(started + 2 * duration);
            assert!(
                tile_items(position)?.contains(&closed),
                "trap {open} must decay to {closed} at its next deadline"
            );
        }
    } else {
        let mut previous = None;
        for (index, (&(position, _), &(open, closed, after_exit, minimum, maximum))) in
            objects.iter().zip(&TRAPS).enumerate()
        {
            assert!(
                tile_items(position)?.contains(&open),
                "trap {open} starts open"
            );
            let before = health().await?;
            owner
                .states
                .test_owner_time
                .store(10_000_001 + u64::try_from(index)? * 2_000_000, Relaxed);
            let moved =
                regression_routed_step(&owner, deps.admitted, actor, StepDirection::East).await?;
            assert_eq!(moved.disposition, StepDisposition::Moved, "trap {open}");
            assert_eq!(
                owner
                    .runtime
                    .lock()
                    .await
                    .read_actor_position(actor)
                    .map_err(debug)?
                    .position(),
                at(i32::from(position.x), i32::from(position.y)),
            );
            if let Some((previous_position, previous_appearance)) = previous {
                assert!(
                    tile_items(previous_position)?.contains(&previous_appearance),
                    "trap after exit at {previous_position:?}"
                );
            }
            let optional_jaw = open == 3482 && matches!(case, Case::OptionalPvp);
            let expected_item = if optional_jaw { open } else { closed };
            assert!(
                tile_items(position)?.contains(&expected_item),
                "trap {open} after StepIn"
            );
            let damage = before
                .checked_sub(health().await?)
                .ok_or("trap healed the player")?;
            if optional_jaw {
                assert_eq!(damage, 0);
            } else {
                assert!(
                    (minimum..=maximum).contains(&damage),
                    "trap {open} dealt {damage}"
                );
            }
            previous = Some((position, if optional_jaw { open } else { after_exit }));
        }
    }
    drop(owner);
    drop(authority);
    drop(seal);
    harness.cleanup().await
}
