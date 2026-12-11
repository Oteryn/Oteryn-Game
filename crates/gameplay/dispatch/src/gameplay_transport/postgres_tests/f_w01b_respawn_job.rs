#[path = "client_e2e/w01b.rs"]
mod client_e2e;

use super::TestResult;
use super::fixture::{debug, id};
use crate::foundation::{
    ChannelRuntimeV1, ExactActorRef, GameSessionId, MovementLocalPosition, WorldId,
};
use crate::monster_owner_cycle::respawn_job::MonsterRespawnJob;

const DEN: MovementLocalPosition = MovementLocalPosition {
    x: 111,
    y: 111,
    floor: 7,
};
const NEAR: MovementLocalPosition = MovementLocalPosition {
    x: 111,
    y: 112,
    floor: 7,
};
const RAT: &str = "oteryn:creature.rat";
// Crystal 201189f8 spawn_monster.hpp:110 and spawn_monster.cpp:376-382.
const WARNING_US: u64 = 3 * 1_400_000;

fn run_case(
    blockable: bool,
    delay_ms: u64,
    retry_ms: u64,
    scenario: impl FnOnce(&mut ChannelRuntimeV1, &mut MonsterRespawnJob) -> TestResult,
) -> TestResult {
    let world = WorldId::decode(&id(42)).map_err(debug)?;
    let (mut runtime, ..) = crate::monster_summon::summon_execution_fixture_for_world(world);
    runtime
        .begin_activation_spawn_sources(vec![(
            vec![(
                (DEN.x, DEN.y, DEN.floor),
                delay_ms,
                RAT.to_owned(),
                20,
                blockable,
            )],
            retry_ms,
        )])
        .map_err(debug)?;
    assert_eq!(
        runtime
            .realize_activation_spawn_window(0)
            .map_err(debug)?
            .realized,
        1
    );
    let (_, cell, live) = runtime.spawn_point_creatures()[0];
    assert_eq!(cell, DEN);
    assert!(runtime.kill_creature_for_test(live.ok_or("original spawn")?));

    let mut job = MonsterRespawnJob::new(&runtime).map_err(debug)?;
    job.pass(&mut runtime, 0, None).map_err(debug)?;
    scenario(&mut runtime, &mut job)
}

fn observer(
    runtime: &mut ChannelRuntimeV1,
    session: GameSessionId,
    cell: MovementLocalPosition,
) -> TestResult<ExactActorRef> {
    let reserved = runtime.reserve_fresh_session(session).map_err(debug)?;
    let actor = runtime.commit_fresh_session(reserved).map_err(debug)?;
    runtime
        .initialize_pinned_test_position(actor, cell)
        .map_err(debug)?;
    Ok(actor)
}

fn den_actors(runtime: &ChannelRuntimeV1) -> TestResult<Vec<ExactActorRef>> {
    Ok(runtime
        .positioned_actor_census()
        .map_err(debug)?
        .into_iter()
        .filter_map(|(actor, position, _)| (position.position() == DEN).then_some(actor))
        .collect())
}

#[test]
fn f_w01b_interested_player_defers_blockable_spawn_until_full_successor_interval() -> TestResult {
    // Crystal 201189f8 spawn_monster.cpp:356-366,376-382.
    let delay_ms = 12_000;
    let delay = delay_ms * 1_000;
    run_case(true, delay_ms, 2_000, |runtime, job| {
        let point = runtime.spawn_point_creatures()[0].0;
        let session = GameSessionId::decode(&id(43)).map_err(debug)?;
        let player = observer(runtime, session, NEAR)?;
        job.pass(runtime, delay, None).map_err(debug)?;
        let blocked = runtime.pending_respawn(point).ok_or("blocked successor")?;
        assert_eq!(
            (blocked.due_micros, blocked.successor, blocked.attempt),
            (2 * delay, 1, 0)
        );
        assert!(den_actors(runtime)?.is_empty());

        runtime
            .remove_terminal_session(session, player)
            .map_err(debug)?;
        job.pass(runtime, 2 * delay - 1, None).map_err(debug)?;
        assert!(den_actors(runtime)?.is_empty());
        job.pass(runtime, 2 * delay, None).map_err(debug)?;
        let live = runtime.spawn_point_creatures()[0]
            .2
            .ok_or("immediate successor")?;
        assert_eq!(den_actors(runtime)?, [live]);
        assert_eq!(runtime.pending_respawn(point), None);
        Ok(())
    })
}

#[test]
fn f_w01b_occupied_spawn_repeats_warning_three_times_then_waits_full_interval() -> TestResult {
    // The accepted D115 occupancy policy adds three configured retries to Crystal's warning.
    for (delay_ms, retry_ms) in [(10_000, 2_000), (17_000, 3_500)] {
        let delay = delay_ms * 1_000;
        let retry = retry_ms * 1_000;
        run_case(false, delay_ms, retry_ms, |runtime, job| {
            let point = runtime.spawn_point_creatures()[0].0;
            let session = GameSessionId::decode(&id(43)).map_err(debug)?;
            let occupant = observer(runtime, session, DEN)?;
            let mut warning = delay;
            for attempt in 0..=3 {
                job.pass(runtime, warning - 1, None).map_err(debug)?;
                assert_eq!(
                    runtime
                        .pending_respawn(point)
                        .ok_or("waiting for warning")?
                        .due_micros,
                    warning
                );
                job.pass(runtime, warning, None).map_err(debug)?;
                let admit = warning + WARNING_US;
                let pending = runtime
                    .pending_respawn(point)
                    .ok_or("warning led to admission deadline")?;
                assert_eq!(
                    (pending.due_micros, pending.attempt, pending.successor),
                    (admit, attempt, 0)
                );
                assert_eq!(den_actors(runtime)?, [occupant]);

                job.pass(runtime, admit, None).map_err(debug)?;
                assert_eq!(den_actors(runtime)?, [occupant]);
                assert_eq!(runtime.spawn_point_creatures()[0].2, None);
                let next = runtime
                    .pending_respawn(point)
                    .ok_or("occupied admission rescheduled")?;
                if attempt < 3 {
                    warning = admit + retry;
                    assert_eq!(
                        (next.due_micros, next.attempt, next.successor),
                        (warning, attempt + 1, 0)
                    );
                } else {
                    assert_eq!(
                        (next.due_micros, next.attempt, next.successor),
                        (admit + delay, 0, 1)
                    );
                }
            }
            let next = runtime
                .pending_respawn(point)
                .ok_or("successor after last retry")?
                .due_micros;
            runtime
                .remove_terminal_session(session, occupant)
                .map_err(debug)?;
            job.pass(runtime, next, None).map_err(debug)?;
            job.pass(runtime, next + WARNING_US - 1, None)
                .map_err(debug)?;
            assert!(den_actors(runtime)?.is_empty());
            job.pass(runtime, next + WARNING_US, None).map_err(debug)?;
            let live = runtime.spawn_point_creatures()[0]
                .2
                .ok_or("successor after occupancy cleared")?;
            assert_eq!(den_actors(runtime)?, [live]);
            assert_eq!(runtime.pending_respawn(point), None);
            Ok(())
        })?;
    }
    Ok(())
}

#[test]
fn f_w01b_reconnecting_and_repeating_the_admit_wake_keeps_one_current_spawn() -> TestResult {
    let delay_ms = 10_000;
    let due = delay_ms * 1_000;
    run_case(false, delay_ms, 2_000, |runtime, job| {
        let point = runtime.spawn_point_creatures()[0].0;
        let previous = GameSessionId::decode(&id(43)).map_err(debug)?;
        let old_observer = observer(runtime, previous, NEAR)?;
        job.pass(runtime, due, None).map_err(debug)?;
        assert!(den_actors(runtime)?.is_empty());

        runtime
            .remove_terminal_session(previous, old_observer)
            .map_err(debug)?;
        let current = GameSessionId::decode(&id(44)).map_err(debug)?;
        let new_observer = observer(runtime, current, NEAR)?;
        assert_ne!(old_observer, new_observer);
        let admit = due + WARNING_US;
        job.pass(runtime, admit - 1, None).map_err(debug)?;
        assert!(den_actors(runtime)?.is_empty());
        job.pass(runtime, admit, None).map_err(debug)?;
        let live = runtime.spawn_point_creatures()[0]
            .2
            .ok_or("new generation at deadline")?;
        let initial_census = runtime.positioned_actor_census().map_err(debug)?;
        assert_eq!(den_actors(runtime)?, [live]);
        assert!(
            initial_census
                .iter()
                .any(|(actor, _, session)| *actor == new_observer && *session == Some(current))
        );
        assert!(
            !initial_census
                .iter()
                .any(|(actor, _, session)| *actor == old_observer || *session == Some(previous))
        );

        for wake in [admit, admit + 50_000] {
            job.pass(runtime, wake, None).map_err(debug)?;
            assert_eq!(
                runtime.positioned_actor_census().map_err(debug)?,
                initial_census
            );
            assert_eq!(runtime.pending_respawn(point), None);
        }
        Ok(())
    })
}

#[test]
fn f_w01b_combat_death_settles_once_and_observer_gets_the_replacement_at_deadline() -> TestResult {
    run_combat_respawn(false)
}

fn run_combat_respawn(client: bool) -> TestResult {
    use super::fixture::{Harness, run};
    use super::{Dependencies, maintain_ready, prepare_current_session};
    use crate::foundation::{CharacterId, CharacterLease};
    use crate::gameplay_transport::connection::FreshAdmissionAuthority;
    use crate::gameplay_transport::kill_reward::DrainOutcome;
    use crate::gameplay_transport::world_spatial::{
        SessionVisibility, VisibilityUpdate, VisibleKind,
    };
    use oteryn_gameplay_content::content::channel_content_pin::ChannelContentPin;
    use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
    use oteryn_gameplay_monster_ai::ai_think::CREATUREAI0_THINK_WINDOW_MICROS;
    use oteryn_protocol_oteryn::{appearance, attack::AttackIntentDisposition};
    use oteryn_simulation_determinism::SemanticTimeMicros;

    const PLAYER: (i32, i32, i16) = (2, 11, -7);
    const SPAWN: (i32, i32, i16) = (1, 11, -7);
    const DELAY_MS: u64 = 12_000;

    let name = "f_w01b_combat_death_settles_once_and_observer_gets_the_replacement_at_deadline";
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run(name, move || {
        run(async move |admin| {
            let harness = Harness::create_quest_reward(admin, "f_w01b_respawn", false).await?;
            prepare_current_session(&harness).await?;
            let seal = harness.recovery.seal_current().map_err(debug)?;
            let authority = harness
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let world = WorldId::decode(&id(42)).map_err(debug)?;
            let (controller, pin) =
                crate::content::native_gameplay::test_support::activated_with_custom_loot_tables(
                    world,
                    Some(include_bytes!(
                        "../../../../../../tools/content-schema/native-gameplay/canary-thalom-world.json"
                    )),
                    None,
                );
            let active = controller.active().ok_or("active content")?;
            let native = active.native_gameplay().ok_or("native content")?;
            let room = pin.qualified_room().clone();
            let channel_pin = ChannelContentPin::from_activation(
                world,
                pin.activation_sequence(),
                pin.identity().server_artifact_digest(),
                pin.identity().client_artifact_digest(),
                room.frame_binding().digest(),
                room.map_revision_digest(),
                PLAYER,
            );
            let mut deps = Dependencies::with_content_and_capacity(
                channel_pin,
                room.clone(),
                crate::spell::cast::v1_spell_book().map_err(debug)?,
                8,
            )?;
            deps.combat_room = Some(room);
            let mut admitted = deps.admitted;
            let actor = deps.actor;
            let session = admitted.game_session_id;
            let mut owner = deps.owner(&harness, &authority);
            owner.active_generation = Some(active);
            owner.clock_origin -= std::time::Duration::from_secs(60);

            sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
                .bind(id(41).as_slice()).execute(&harness.pool).await?;
            sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 4)")
                .bind(world.as_bytes().as_slice()).bind(admitted.channel_id.as_bytes().as_slice())
                .execute(&harness.pool).await?;
            sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid, encode($2,'hex')::uuid, $3::text::numeric(20,0), NULL, $4, $5, $6)")
                .bind(world.as_bytes().as_slice()).bind(admitted.channel_id.as_bytes().as_slice())
                .bind(pin.activation_sequence().to_string())
                .bind(pin.identity().server_artifact_digest().as_slice())
                .bind(pin.identity().client_artifact_digest().as_slice())
                .bind(pin.qualified_room().frame_binding().digest().as_slice())
                .execute(&harness.pool).await?;

            let (point, first) = {
                let mut runtime = owner.runtime.lock().await;
                native
                    .install_companion_policies(&mut runtime)
                    .map_err(debug)?;
                runtime
                    .initialize_first_entry_position(actor)
                    .map_err(debug)?;
                runtime
                    .bind_attacker_lease(
                        actor,
                        session,
                        CharacterLease::new(CharacterId::decode(&id(41)).map_err(debug)?, 2)
                            .map_err(debug)?,
                    )
                    .map_err(debug)?;
                let health =
                    u64::try_from(runtime.companion_policy(RAT).map_err(debug)?.maximum_health)?;
                runtime
                    .realize_activation_spawns(vec![(
                        vec![SPAWN],
                        DELAY_MS,
                        2_000,
                        RAT.into(),
                        health,
                    )])
                    .map_err(debug)?;
                let (point, _, first) = runtime.spawn_point_creatures()[0];
                (point, first.ok_or("initial spawn")?)
            };
            {
                let runtime = owner.runtime.lock().await;
                assert!(
                    owner
                        .states
                        .spell_states
                        .lock()
                        .await
                        .initialize(
                            &runtime,
                            actor,
                            session,
                            crate::spell::cast::CharacterCastFacts {
                                vocation: crate::spell::Vocation::Monk,
                                level: 50,
                                max_health: 185,
                                ..crate::gameplay_transport::actor_spell::tests::FACTS
                            },
                            (3, 7_000_000),
                            owner.owner_now(),
                        )
                        .is_some()
                );
            }
            owner.admit_progression_session(&mut admitted).await;
            assert!(owner.progression_binding(session).is_some());

            let initial = owner
                .observe_visible_entities(actor)
                .await
                .ok_or("initial view")?;
            let mut visibility = SessionVisibility::default();
            visibility
                .snapshot(&initial, &mut |_| Ok(()))
                .map_err(debug)?;
            let before = initial
                .entities
                .iter()
                .find(|entity| entity.kind == VisibleKind::Creature)
                .ok_or("initial rat")?;
            let target = appearance::EntityRef {
                identity: first.placement_identity(),
                generation: first.actor_local_generation(),
            };
            assert_eq!(
                (before.identity, before.generation),
                (target.identity, target.generation)
            );
            let first_look = owner
                .appearance_observation(actor, session, vec![target])
                .await
                .ok_or("initial appearance")?;
            assert_eq!(first_look.bindings.len(), 1);
            if client {
                client_e2e::exercise(&harness, &owner, admitted, target, DELAY_MS).await?;
                drop(owner);
                drop(authority);
                drop(seal);
                return harness.cleanup().await;
            }
            assert_eq!(
                owner.attack_target(actor, session, 1, Some(target)).await,
                AttackIntentDisposition::Ok
            );

            let mut killed_at = None;
            // The job admits on owner windows. Kill on a window boundary so the exact
            // authored deadline is also a wake, with a separate observation just before it.
            let start = owner
                .owner_now()
                .get()
                .div_ceil(CREATUREAI0_THINK_WINDOW_MICROS)
                * CREATUREAI0_THINK_WINDOW_MICROS;
            for swing in 0..64 {
                let now = SemanticTimeMicros::from_micros(start + swing * 3_000_000);
                owner.refresh_attack_weapon_at(actor, session, now).await;
                owner.drain_auto_attacks_at(now).await;
                if owner
                    .states
                    .attack
                    .lock()
                    .await
                    .kills()
                    .has_session(session)
                {
                    killed_at = Some(now.get());
                    break;
                }
            }
            let killed_at = killed_at.ok_or("normal combat must queue the rat's death")?;
            let after = owner
                .observe_visible_entities(actor)
                .await
                .ok_or("post-death view")?;
            let VisibilityUpdate::Delta(death) =
                visibility.refresh(&after, &mut |_| Ok(())).map_err(debug)?
            else {
                return Err("the old generation must leave the observer's view".into());
            };
            assert_eq!(death.leave, [target]);
            assert!(death.enter.is_empty());

            for _ in 0..8 {
                if owner.drain_kill_rewards(session).await == DrainOutcome::Drained {
                    break;
                }
                maintain_ready(&harness.root).await?;
            }
            assert!(
                !owner
                    .states
                    .attack
                    .lock()
                    .await
                    .kills()
                    .has_session(session)
            );
            let receipts = || async {
                sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_character_xp_receipts")
                    .fetch_one(&harness.pool)
                    .await
            };
            assert_eq!(receipts().await?, 1);

            let due = killed_at + DELAY_MS * 1_000;
            let admit = due + WARNING_US;
            let (successor, mut job) = {
                let mut runtime = owner.runtime.lock().await;
                let mut job = MonsterRespawnJob::new(&runtime).map_err(debug)?;
                job.pass(&mut runtime, killed_at, None).map_err(debug)?;
                assert_eq!(
                    runtime
                        .pending_respawn(point)
                        .ok_or("death scheduled")?
                        .due_micros,
                    due
                );
                job.pass(&mut runtime, due, None).map_err(debug)?;
                job.pass(&mut runtime, admit - 1, None).map_err(debug)?;
                assert_eq!(runtime.spawn_point_creatures()[0].2, None);
                job.pass(&mut runtime, admit, None).map_err(debug)?;
                (
                    runtime.spawn_point_creatures()[0]
                        .2
                        .ok_or("replacement at deadline")?,
                    job,
                )
            };
            assert_ne!(successor, first);
            let current = owner
                .observe_visible_entities(actor)
                .await
                .ok_or("successor view")?;
            let creatures: Vec<_> = current
                .entities
                .iter()
                .filter(|entity| entity.kind == VisibleKind::Creature)
                .collect();
            assert_eq!(creatures.len(), 1);
            let replacement = appearance::EntityRef {
                identity: successor.placement_identity(),
                generation: successor.actor_local_generation(),
            };
            assert_eq!(
                (creatures[0].identity, creatures[0].generation),
                (replacement.identity, replacement.generation)
            );
            assert_eq!(creatures[0].position, before.position);
            let VisibilityUpdate::Delta(spawn) = visibility
                .refresh(&current, &mut |_| Ok(()))
                .map_err(debug)?
            else {
                return Err("the successor must enter the observer's view".into());
            };
            assert_eq!(spawn.enter.len(), 1);
            assert_eq!(spawn.enter[0].entity, replacement);
            assert!(spawn.leave.is_empty());

            {
                let mut runtime = owner.runtime.lock().await;
                job.pass(&mut runtime, admit, None).map_err(debug)?;
            }
            let repeated = owner
                .observe_visible_entities(actor)
                .await
                .ok_or("repeated view")?;
            assert_eq!(
                visibility
                    .refresh(&repeated, &mut |_| Ok(()))
                    .map_err(debug)?,
                VisibilityUpdate::Unchanged
            );
            assert_eq!(
                owner.attack_target(actor, session, 1, Some(target)).await,
                AttackIntentDisposition::TargetNotVisible
            );

            let look = owner
                .appearance_observation(actor, session, vec![replacement])
                .await
                .ok_or("replacement appearance")?;
            assert_eq!(look.bindings.len(), 1);
            assert_eq!(look.bindings[0].look, first_look.bindings[0].look);
            assert_eq!(
                owner.drain_kill_rewards(session).await,
                DrainOutcome::Drained
            );
            assert_eq!(receipts().await?, 1);

            drop(owner);
            drop(authority);
            drop(seal);
            harness.cleanup().await?;
            eprintln!("POSTGRES_CASE_COMPLETED {name}");
            Ok(())
        })
    })
}
