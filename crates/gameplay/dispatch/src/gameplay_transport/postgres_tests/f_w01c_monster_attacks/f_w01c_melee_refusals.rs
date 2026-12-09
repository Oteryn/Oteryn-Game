use super::super::fixture::{Harness, debug, id};
use super::super::loop_monster_fixtures::fixture::{cell, dependencies, run_case};
use super::super::{TestResult, prepare_current_session};
use crate::foundation::{ControlLossMark, ExactActorRef, GameSessionId, MovementLocalPosition};
use crate::gameplay_transport::ComposedFreshAdmission;
use oteryn_simulation_determinism::SemanticTimeMicros;

#[test]
fn w01c_rat_leaves_a_protected_player_untargeted_until_reentry_expires() -> TestResult {
    run_case(async |harness| {
        melee_case(harness, Refusal::Protected).await?;
        eprintln!(
            "POSTGRES_CASE_COMPLETED w01c_rat_leaves_a_protected_player_untargeted_until_reentry_expires"
        );
        Ok(())
    })
}

#[test]
fn w01c_out_of_reach_rat_selects_no_melee_until_the_player_is_adjacent() -> TestResult {
    run_case(async |harness| {
        melee_case(harness, Refusal::OutOfReach).await?;
        eprintln!(
            "POSTGRES_CASE_COMPLETED w01c_out_of_reach_rat_selects_no_melee_until_the_player_is_adjacent"
        );
        Ok(())
    })
}

#[derive(Clone, Copy)]
enum Refusal {
    Protected,
    OutOfReach,
}

async fn melee_case(harness: &Harness, refusal: Refusal) -> TestResult {
    prepare_current_session(harness).await?;
    let seal = harness.recovery.seal_current().map_err(debug)?;
    let authority = harness
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, pin) =
        crate::content::native_gameplay::test_support::activated_loop_monster(world, false);
    let active = controller.active().ok_or("active native generation")?;
    let (deps, rat) = dependencies(active, &pin)?;
    let mut owner = deps.owner(harness, &authority);
    owner.active_generation = Some(active);
    owner.movement_cells = deps.room.movement_cells().into();
    let (player, session) = (deps.actor, deps.admitted.game_session_id);
    let start = owner.owner_now().get() + 10_000_000;
    let player_tile = {
        let mut runtime = owner.runtime.lock().await;
        if matches!(refusal, Refusal::Protected) {
            runtime
                .record_control_loss(
                    player,
                    session,
                    ControlLossMark {
                        epoch: 1,
                        grace_deadline: i64::MAX,
                    },
                )
                .map_err(debug)?;
            runtime
                .restore_control_after_committed_reentry(player, session, 1, start)
                .map_err(debug)?;
        }
        let mut states = owner.states.spell_states.lock().await;
        states
            .initialize(
                &runtime,
                player,
                session,
                crate::gameplay_transport::actor_spell::tests::FACTS,
                (0, 0),
                SemanticTimeMicros::from_micros(start),
            )
            .ok_or("admitted player vitals")?;
        runtime
            .read_actor_position(player)
            .map_err(debug)?
            .position()
    };
    let before = health(&owner, player, session).await?;
    let mut witnessed_refusal = false;
    for tick in 0..4 {
        let now = start + tick * 1_000_000;
        if matches!(refusal, Refusal::OutOfReach) {
            relocate_rat(&owner, rat, cell(-1)).await?;
        }
        owner.root.await_ready().await?;
        owner
            .drain_monster_melee_at(SemanticTimeMicros::from_micros(now))
            .await;
        let states = owner.states.spell_states.lock().await;
        let ai = &states.monster_melee.creature_ai;
        match refusal {
            Refusal::Protected => {
                if let Some(state) = ai.state(rat) {
                    assert_eq!(
                        state.target(),
                        None,
                        "protected player is omitted from the native target list"
                    );
                    witnessed_refusal = true;
                }
            }
            Refusal::OutOfReach => {
                if let Some(selection) = ai.native_melee_selection(rat, 0) {
                    assert_eq!(selection.target, None, "due melee has no reachable target");
                    assert_eq!(ai.state(rat).and_then(|state| state.target()), Some(player));
                    witnessed_refusal = true;
                }
            }
        }
        drop(states);
        assert_eq!(health(&owner, player, session).await?, before);
    }
    assert!(
        witnessed_refusal,
        "an actual native Think must exercise the refusal"
    );

    // Crystal 201189f8, data-global/monster/mammals/rat.lua:85-87.
    // The positive control uses the same Rat and the same Player after the
    // refusal condition is removed. A legal roll can be zero.
    let adjacent = MovementLocalPosition {
        y: player_tile.y + 1,
        ..player_tile
    };
    for tick in 4..36 {
        relocate_rat(&owner, rat, adjacent).await?;
        owner.root.await_ready().await?;
        owner
            .drain_monster_melee_at(SemanticTimeMicros::from_micros(start + tick * 1_000_000))
            .await;
        let after = health(&owner, player, session).await?;
        if after != before {
            assert!((1..=8).contains(&(before.0 - after.0)));
            assert_eq!(after.1, before.1 + 1);
            return Ok(());
        }
    }
    Err("the same Rat never hit the eligible adjacent player".into())
}

async fn health(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    player: ExactActorRef,
    session: GameSessionId,
) -> TestResult<(u32, u64)> {
    let runtime = owner.runtime.lock().await;
    let states = owner.states.spell_states.lock().await;
    let state = states
        .get(&runtime, player, session)
        .ok_or("admitted player vitals")?;
    Ok((state.vitals().health, state.revision()))
}

async fn relocate_rat(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    rat: ExactActorRef,
    at: MovementLocalPosition,
) -> TestResult {
    let mut runtime = owner.runtime.lock().await;
    let previous = runtime.read_actor_position(rat).map_err(debug)?;
    if previous.position() != at {
        runtime
            .borrow_movement_position()
            .commit_creature_relocation(rat, previous, at)
            .map_err(debug)?;
    }
    Ok(())
}
