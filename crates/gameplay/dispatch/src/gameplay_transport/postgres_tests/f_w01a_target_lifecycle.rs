//! W01a target selection and movement driven by the channel's monster owner.
use super::fixture::{Harness, debug, id, run};
use super::loop_monster_fixtures::fixture::{cell, dependencies};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::foundation::{ExactActorRef, GameSessionId, MovementLocalPosition};
use crate::gameplay_transport::{
    ComposedFreshAdmission, last_position::AdmissionPosition, world_spatial as spatial,
};
use oteryn_simulation_determinism::SemanticTimeMicros;

#[path = "f_w01a_target_lifecycle/f_w01a_profile_admission.rs"]
mod f_w01a_profile_admission;
#[path = "f_w01a_target_lifecycle/f_w01a_queued_cast.rs"]
mod f_w01a_queued_cast;
#[path = "f_w01a_target_lifecycle/f_w01a_stale_room.rs"]
mod f_w01a_stale_room;

#[derive(Clone, Copy)]
enum Scenario {
    Chase,
    ReplaceTarget,
    ProtectedTile,
    FleeingCast,
}

#[test]
fn f_w01a_rat_chases_hits_and_flees_from_the_admitted_player() -> TestResult {
    run_case("f_w01a_chase", Scenario::Chase)
}

#[test]
fn f_w01a_rat_retires_despawned_target_and_acquires_replacement_generation() -> TestResult {
    run_case("f_w01a_replace", Scenario::ReplaceTarget)
}

#[test]
fn f_w01a_rat_refuses_protected_player_and_hits_after_zone_exit() -> TestResult {
    run_case("f_w01a_protected", Scenario::ProtectedTile)
}

#[test]
fn f_w01a_fleeing_rat_still_commits_its_ranged_field_once() -> TestResult {
    run_case("f_w01a_flee_cast", Scenario::FleeingCast)
}

fn run_case(name: &'static str, case: Scenario) -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            run(async |admin| {
                let harness =
                    Harness::create_with_admission_seed(admin, name, false, false).await?;
                let result = scenario(&harness, case).await;
                let cleanup = harness.cleanup().await;
                result?;
                cleanup?;
                eprintln!("POSTGRES_CASE_COMPLETED {name}");
                Ok(())
            })
            .map_err(|error| format!("{error:?}"))
        })?
        .join()
        .unwrap_or_else(|payload| std::panic::resume_unwind(payload))
        .map_err(Into::into)
}

async fn scenario(harness: &Harness, case: Scenario) -> TestResult {
    prepare_current_session(harness).await?;
    let seal = harness.recovery.seal_current().map_err(debug)?;
    let authority = harness
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, pin) = crate::content::native_gameplay::test_support::activated_loop_monster(
        world,
        matches!(case, Scenario::FleeingCast),
    );
    let active = controller.active().ok_or("active content")?;
    let (deps, rat) = dependencies(active, &pin)?;
    if matches!(case, Scenario::ProtectedTile) {
        move_player(&deps, &[at(1, 11), at(1, 10), at(0, 10)]).await?;
        crate::movement::relocate::relocate_creature(
            &mut *deps.runtime.lock().await,
            rat,
            deps.room.movement_cells(),
            &std::collections::BTreeSet::new(),
            at(0, 11),
        )
        .map_err(debug)?;
    } else {
        move_player(&deps, &[at(3, 11), at(4, 11), cell(4)]).await?;
    }
    let mut owner = deps.owner(harness, &authority);
    owner.active_generation = Some(active);
    owner.movement_cells = deps.room.movement_cells().into();
    let session = deps.admitted.game_session_id;
    if matches!(case, Scenario::FleeingCast) {
        // Admit the rat and run the initial spawn population turn before wounding it.
        drain(&owner, 10).await;
    }
    deps.initialize_player(&owner, deps.actor, session).await;
    match case {
        Scenario::Chase => chase_and_flee(harness, &deps, &owner, rat).await,
        Scenario::ReplaceTarget => target_replacement(&deps, &owner, rat, session).await,
        Scenario::ProtectedTile => protected_tile(&deps, &owner, rat).await,
        Scenario::FleeingCast => fleeing_cast(harness, &deps, &owner, rat).await,
    }
}

async fn move_player(deps: &Dependencies, route: &[MovementLocalPosition]) -> TestResult {
    let mut runtime = deps.runtime.lock().await;
    for &destination in route {
        let from = runtime.read_actor_position(deps.actor).map_err(debug)?;
        runtime
            .borrow_movement_position()
            .commit_cardinal(from, destination)
            .map_err(debug)?;
    }
    Ok(())
}

fn at(x: i32, y: i32) -> MovementLocalPosition {
    MovementLocalPosition { x, y, floor: -7 }
}

fn distance(from: MovementLocalPosition, to: MovementLocalPosition) -> u32 {
    from.x.abs_diff(to.x).max(from.y.abs_diff(to.y))
}

async fn position(deps: &Dependencies, actor: ExactActorRef) -> TestResult<MovementLocalPosition> {
    Ok(deps
        .runtime
        .lock()
        .await
        .read_actor_position(actor)
        .map_err(debug)?
        .position())
}

async fn selection(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    rat: ExactActorRef,
) -> TestResult<(Option<ExactActorRef>, bool)> {
    let states = owner.states.spell_states.lock().await;
    let think = states
        .monster_melee
        .creature_ai
        .state(rat)
        .ok_or("admitted rat think")?;
    Ok((think.target(), think.is_fleeing()))
}

async fn drain(owner: &ComposedFreshAdmission<'_, '_, '_>, second: u64) {
    owner
        .drain_monster_melee_at(SemanticTimeMicros::from_micros(second * 1_000_000))
        .await;
}

async fn health(
    deps: &Dependencies,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
) -> TestResult<u32> {
    let runtime = deps.runtime.lock().await;
    let states = owner.states.spell_states.lock().await;
    Ok(states
        .get(&runtime, deps.actor, deps.admitted.game_session_id)
        .ok_or("admitted player vitals")?
        .vitals()
        .health)
}

async fn chase_and_flee(
    harness: &Harness,
    deps: &Dependencies,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    rat: ExactActorRef,
) -> TestResult {
    let session = deps.admitted.game_session_id;
    let fence = owner
        .current_monk_fence(session)
        .await
        .map_err(|()| "current player fence")?
        .ok_or("current player session")?;
    assert!(owner.track_restored(session, deps.actor, &AdmissionPosition::FirstLogin, fence));
    let before = health(deps, owner).await?;
    let entity = spatial::EntityRef {
        identity: rat.placement_identity(),
        generation: rat.actor_local_generation(),
    };
    let mut view = spatial::SessionVisibility::default();
    let channel = owner
        .observe_channel_entities(deps.actor)
        .await
        .ok_or("initial channel entities")?;
    let snapshot = view.snapshot(&channel, &mut |_| Ok(())).map_err(debug)?;
    assert!(snapshot.entities.iter().any(|row| row.entity == entity));
    let player = position(deps, deps.actor).await?;
    let initial = distance(position(deps, rat).await?, player);
    assert!(initial > 1);
    drain(owner, 10).await;
    assert_eq!(selection(owner, rat).await?, (Some(deps.actor), false));
    let mut hit_tick = None;
    for second in 11..=32 {
        drain(owner, second).await;
        if health(deps, owner).await? < before {
            hit_tick = Some(second);
            break;
        }
    }
    let hit_tick = hit_tick.ok_or("the chasing rat never hit the player")?;
    let chased = distance(position(deps, rat).await?, player);
    assert_eq!(chased, 1, "the owner moves the rat to melee distance");
    let chase_delta = visibility_delta(owner, deps.actor, &mut view).await?;
    let chased_position = chase_delta
        .update
        .iter()
        .find(|row| row.entity == entity)
        .ok_or("visible chase update")?
        .position;
    let damaged = health(deps, owner).await?;
    drain(owner, hit_tick).await;
    assert_eq!(
        health(deps, owner).await?,
        damaged,
        "replaying the owner instant cannot hit twice"
    );
    assert_eq!(owner.write_due_last_positions(true).await, 0);
    let durable: Option<i64> = sqlx::query_scalar(
        "SELECT health::bigint FROM game_character_last_positions WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(id(41).as_slice())
    .fetch_one(&harness.pool)
    .await?;
    assert_eq!(durable, Some(i64::from(damaged)));

    // Crystal 201189f8, src/creatures/monsters/monster.cpp:52-54 and 1204-1205.
    deps.runtime
        .lock()
        .await
        .set_test_creature_health(rat, 5)
        .map_err(debug)?;
    for second in hit_tick + 1..=hit_tick + 5 {
        drain(owner, second).await;
    }
    assert_eq!(selection(owner, rat).await?, (Some(deps.actor), true));
    assert!(
        distance(position(deps, rat).await?, player) > chased,
        "the owner moves the wounded rat away from its target"
    );
    let flee_delta = visibility_delta(owner, deps.actor, &mut view).await?;
    let flee_position = flee_delta
        .update
        .iter()
        .find(|row| row.entity == entity)
        .ok_or("visible flee update")?
        .position;
    assert_ne!(flee_position, chased_position);

    deps.runtime
        .lock()
        .await
        .remove_test_actor(rat)
        .map_err(debug)?;
    let vanish_delta = visibility_delta(owner, deps.actor, &mut view).await?;
    assert_eq!(vanish_delta.leave, vec![entity]);
    let capabilities = &[spatial::CAPABILITY_WORLD_SPATIAL_ENTITIES];
    let mut captured = vec![
        spatial::encode_visibility_snapshot(capabilities, &snapshot)
            .map_err(debug)?
            .1,
    ];
    for delta in [&chase_delta, &flee_delta, &vanish_delta] {
        captured.push(
            spatial::encode_visibility_delta(capabilities, delta)
                .map_err(debug)?
                .1,
        );
    }
    eprintln!("W01A_SPATIAL_CAPTURE {}", serde_json::to_string(&captured)?);
    Ok(())
}

async fn visibility_delta(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    observer: ExactActorRef,
    view: &mut spatial::SessionVisibility,
) -> TestResult<spatial::WorldSpatialEntitiesDelta> {
    let channel = owner
        .observe_channel_entities(observer)
        .await
        .ok_or("current channel entities")?;
    match view.refresh(&channel, &mut |_| Ok(())).map_err(debug)? {
        spatial::VisibilityUpdate::Delta(delta) => Ok(delta),
        _ => Err("expected a served spatial delta".into()),
    }
}

async fn target_replacement(
    deps: &Dependencies,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    rat: ExactActorRef,
    session: GameSessionId,
) -> TestResult {
    drain(owner, 10).await;
    assert_eq!(selection(owner, rat).await?.0, Some(deps.actor));
    deps.runtime
        .lock()
        .await
        .remove_terminal_session(session, deps.actor)
        .map_err(debug)?;
    drain(owner, 11).await;
    assert_eq!(
        selection(owner, rat).await?.0,
        None,
        "the despawned player is dropped"
    );

    let new_session = GameSessionId::decode(&id(51)).map_err(debug)?;
    let replacement = {
        let mut runtime = deps.runtime.lock().await;
        let reservation = runtime.reserve_fresh_session(new_session).map_err(debug)?;
        let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .initialize_source_pinned_lab_player_position(actor, new_session, at(3, 11))
            .map_err(debug)?;
        actor
    };
    assert!(replacement.actor_local_generation() > deps.actor.actor_local_generation());
    assert!(
        deps.runtime
            .lock()
            .await
            .read_actor_position(deps.actor)
            .is_err()
    );
    deps.initialize_player(owner, replacement, new_session)
        .await;
    drain(owner, 12).await;
    assert_eq!(selection(owner, rat).await?.0, Some(replacement));
    Ok(())
}

async fn protected_tile(
    deps: &Dependencies,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    rat: ExactActorRef,
) -> TestResult {
    let before = health(deps, owner).await?;
    for second in 10..=14 {
        drain(owner, second).await;
        assert_eq!(selection(owner, rat).await?.0, None);
        assert_eq!(health(deps, owner).await?, before);
    }

    move_player(deps, &[at(1, 10), at(1, 11)]).await?;
    let mut acquired = false;
    for second in 15..=30 {
        drain(owner, second).await;
        acquired |= selection(owner, rat).await?.0 == Some(deps.actor);
        if health(deps, owner).await? < before {
            break;
        }
    }
    assert!(
        acquired,
        "protection does not prevent later acquisition on a legal tile"
    );
    assert!(health(deps, owner).await? < before);
    Ok(())
}

async fn field_occurrences(harness: &Harness, rat: ExactActorRef) -> TestResult<Vec<String>> {
    const ABILITY: &str = "oteryn:ability.creature.angry_demon.attack-4";
    Ok(sqlx::query_scalar(
        "SELECT creature_occurrence FROM game_spell_item_receipts WHERE cause_kind = 1 AND creature_placement = $1 AND spell_production_key = $2 ORDER BY creature_occurrence",
    )
    .bind(rat.placement_identity().as_slice())
    .bind(ABILITY)
    .fetch_all(&harness.pool)
    .await?)
}

async fn fleeing_cast(
    harness: &Harness,
    deps: &Dependencies,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    rat: ExactActorRef,
) -> TestResult {
    assert!(field_occurrences(harness, rat).await?.is_empty());
    // Crystal 201189f8, src/creatures/monsters/monster.cpp:1204-1205,1263-1268.
    // The LOOP fixture gives the rat the Angry Demon's target-centred field.
    // Fleeing suppresses melee while the ranged entry can still commit its field.
    deps.runtime
        .lock()
        .await
        .set_test_creature_health(rat, 1)
        .map_err(debug)?;
    let mut fled_at = None;
    for second in 11..=18 {
        drain(owner, second).await;
        if selection(owner, rat).await? == (Some(deps.actor), true) {
            fled_at = Some(second);
            break;
        }
    }
    let fled_at = fled_at.ok_or("the wounded rat never entered its flee state")?;
    let occurrences = field_occurrences(harness, rat).await?;
    assert_eq!(
        occurrences.len(),
        1,
        "a fleeing rat still casts its due ranged entry"
    );
    assert!(occurrences[0].starts_with("ai-profile:"));
    drain(owner, fled_at).await;
    assert_eq!(field_occurrences(harness, rat).await?, occurrences);
    Ok(())
}
