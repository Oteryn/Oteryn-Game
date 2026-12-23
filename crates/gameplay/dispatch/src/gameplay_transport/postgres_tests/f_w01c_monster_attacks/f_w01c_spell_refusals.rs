use super::super::fixture::{Harness, debug, id};
use super::super::loop_monster_fixtures::fixture::{cell, dependencies, run_case};
use super::super::srx3_native_source_cast_fixtures::drain_ready_monster_melee_at;
use super::super::{TestResult, prepare_current_session};
use crate::foundation::{ExactActorRef, GameSessionId, MovementLocalPosition};
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::monster_profile_cycle::with_native_ai_seed;
use oteryn_gameplay_domain::domain::condition::{ConditionType, StatusKind};

#[test]
fn w01c_hunter_arrow_is_refused_when_the_target_is_behind_a_projectile_wall() -> TestResult {
    run_case(async |harness| {
        run_spell_case(harness, SpellCase::BlockedArrow).await?;
        eprintln!(
            "POSTGRES_CASE_COMPLETED w01c_hunter_arrow_is_refused_when_the_target_is_behind_a_projectile_wall"
        );
        Ok(())
    })
}

#[test]
fn w01c_monster_drunkenness_cannot_apply_to_an_immune_player() -> TestResult {
    run_case(async |harness| {
        run_spell_case(harness, SpellCase::SuppressedDrunk).await?;
        eprintln!(
            "POSTGRES_CASE_COMPLETED w01c_monster_drunkenness_cannot_apply_to_an_immune_player"
        );
        Ok(())
    })
}

#[derive(Clone, Copy)]
enum SpellCase {
    BlockedArrow,
    SuppressedDrunk,
}

async fn run_spell_case(harness: &Harness, case: SpellCase) -> TestResult {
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
    let (key, blocked_at, open_at, entry) = match case {
        SpellCase::BlockedArrow => ("oteryn:creature.hunter", cell(7), cell(-2), 1),
        SpellCase::SuppressedDrunk => {
            ("oteryn:creature.animated_ogre_brute", cell(-2), cell(-2), 2)
        }
    };
    let start = owner.owner_now().get() + 10_000_000;
    let monster = {
        use crate::movement::{CardinalStep, MovementEngineeringSelection, step_cardinal};
        let mut runtime = owner.runtime.lock().await;
        runtime.remove_encounter_actor(rat).map_err(debug)?;
        let before = runtime.read_actor_position(player).map_err(debug)?;
        let cells = deps.room.movement_cells();
        let selection = MovementEngineeringSelection {
            owner_context: before.context(),
            content_scope: cells.scope(),
        };
        let moved = step_cardinal(
            &mut runtime.borrow_movement_position(),
            player,
            before,
            &selection,
            cells.index(),
            CardinalStep::South,
        )
        .map_err(debug)?;
        assert_eq!(moved.position(), cell(2));
        let wall = cells
            .spell_tiles()
            .lookup(
                cells.scope(),
                crate::content::LogicalCell { x: 5, y: 12, z: -7 },
            )
            .map_err(debug)?;
        assert!(wall.flags().block_projectile);
        let pin = runtime.content_pin().clone();
        let monster = runtime
            .realize_native_qualification_spawn(pin, key, blocked_at)
            .map_err(debug)?
            .actor;
        let mut states = owner.states.spell_states.lock().await;
        states
            .initialize(
                &runtime,
                player,
                session,
                crate::spell::cast::CharacterCastFacts {
                    max_health: 20_000,
                    ..crate::gameplay_transport::actor_spell::tests::FACTS
                },
                (0, 0),
                owner.owner_now(),
            )
            .ok_or("admitted player vitals")?;
        monster
    };
    if matches!(case, SpellCase::SuppressedDrunk) {
        set_drunk_immunity(&owner, player, session, true).await?;
    }
    let (start_health, _) = health(&owner, player, session).await?;
    let mut refused = None;
    for tick in 0..32 {
        let now = start + tick * 1_000_000;
        relocate_monster(&owner, monster, blocked_at).await?;
        let seed = issuing_seed(&owner, monster, entry).await?;
        with_native_ai_seed(seed, drain_ready_monster_melee_at(&owner, now)).await?;
        let states = owner.states.spell_states.lock().await;
        let report = states
            .monster_melee
            .creature_ai
            .last_report_for_test(monster);
        let selected = report.is_some_and(|turn| {
            turn.proposals
                .iter()
                .any(|p| p.entry_index == entry && p.target == player)
        });
        drop(states);
        match case {
            SpellCase::BlockedArrow => assert_eq!(
                health(&owner, player, session).await?.0,
                start_health,
                "the authored wall blocks the selected Hunter arrow",
            ),
            SpellCase::SuppressedDrunk => assert!(!drunk(&owner, player, session, now).await?),
        }
        if selected {
            refused = Some(tick);
            break;
        }
    }
    let refused = refused.ok_or("a real native Think must issue the tested spell")?;
    if matches!(case, SpellCase::SuppressedDrunk) {
        set_drunk_immunity(&owner, player, session, false).await?;
    }

    // Positively witness a cast by the same actor after removing the refusal
    // condition. This also rules out a fixture that simply never attacks.
    for tick in refused + 1..refused + 33 {
        let now = start + tick * 1_000_000;
        relocate_monster(&owner, monster, open_at).await?;
        let (before, _) = health(&owner, player, session).await?;
        let seed = issuing_seed(&owner, monster, entry).await?;
        with_native_ai_seed(seed, drain_ready_monster_melee_at(&owner, now)).await?;
        let changed = match case {
            SpellCase::BlockedArrow => {
                let (after, _) = health(&owner, player, session).await?;
                if after < before {
                    assert!((1..=100).contains(&(before - after)));
                    true
                } else {
                    false
                }
            }
            SpellCase::SuppressedDrunk => drunk(&owner, player, session, now).await?,
        };
        if changed {
            return Ok(());
        }
    }
    Err("the same spell never affected an eligible player".into())
}

/// The default seed is the content digest, so each content change draws other thinks. Pick a
/// seed whose real draws issue `entry` at the next think. A step or a relocation of the
/// monster spends one more occurrence on its movement melee retry, so the next think takes
/// one of the three occurrences after the last report.
async fn issuing_seed(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    monster: ExactActorRef,
    entry: usize,
) -> TestResult<[u8; 32]> {
    use crate::ai_think::{
        ThinkOccurrence,
        profile_schedule::{ScheduleList, decision_occurrence},
    };
    use oteryn_simulation_determinism::{GameplayDecisionRoot, deterministic_decision_u64};
    // The drunkenness entry has the lowest chance of the tested spells.
    const CHANCE_PPM: u64 = 100_000;
    let last = owner
        .states
        .spell_states
        .lock()
        .await
        .monster_melee
        .creature_ai
        .last_report_for_test(monster)
        .map_or(0, |report| report.sequence);
    let next = [1, 2, 3].map(|step| {
        decision_occurrence(ThinkOccurrence {
            actor: monster,
            sequence: last + step,
        })
    });
    for candidate in 0..=u16::MAX {
        let mut seed = [0; 32];
        seed[..2].copy_from_slice(&candidate.to_be_bytes());
        let root = GameplayDecisionRoot::from_bytes(seed);
        if next.iter().all(|&occurrence| {
            deterministic_decision_u64(
                &root,
                occurrence,
                ScheduleList::Attack.purpose(),
                entry as u64,
            )
            .is_ok_and(|draw| draw % 1_000_000 < CHANCE_PPM)
        }) {
            return Ok(seed);
        }
    }
    Err("no seed issues the tested spell at the next think".into())
}

async fn set_drunk_immunity(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    player: ExactActorRef,
    session: GameSessionId,
    immune: bool,
) -> TestResult {
    let runtime = owner.runtime.lock().await;
    let mut states = owner.states.spell_states.lock().await;
    let state = states
        .get_mut(&runtime, player, session)
        .ok_or("admitted player")?;
    // Install the target facts which the equipment owner publishes for the
    // Dwarven Ring. The native monster callback still owns the condition attempt.
    let suppressed = immune.then_some(ConditionType::Status(StatusKind::Drunk));
    assert_eq!(
        state
            .conditions
            .set_suppressed(suppressed.into_iter().collect()),
        0
    );
    Ok(())
}

async fn drunk(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    player: ExactActorRef,
    session: GameSessionId,
    now: u64,
) -> TestResult<bool> {
    let runtime = owner.runtime.lock().await;
    let states = owner.states.spell_states.lock().await;
    let state = states
        .get(&runtime, player, session)
        .ok_or("admitted player")?;
    Ok(state.conditions.has_status(StatusKind::Drunk, now))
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

async fn relocate_monster(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    monster: ExactActorRef,
    at: MovementLocalPosition,
) -> TestResult {
    let mut runtime = owner.runtime.lock().await;
    let previous = runtime.read_actor_position(monster).map_err(debug)?;
    if previous.position() != at {
        runtime
            .borrow_movement_position()
            .commit_creature_relocation(monster, previous, at)
            .map_err(debug)?;
    }
    Ok(())
}
