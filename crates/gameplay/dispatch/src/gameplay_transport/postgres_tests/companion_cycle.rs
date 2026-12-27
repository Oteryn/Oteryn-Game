//! C13/C16c: the Channel's monster pass drives the creatures of a player. A summon attacks what
//! its master attacks and the master gets the kill, a wild monster bites it, and one whose
//! master is too far away is gone.
use super::fixture::{Harness, debug, id};
use super::loop_monster_fixtures::fixture::{dependencies, run_case};
use super::{TestResult, prepare_current_session};
use crate::foundation::{CharacterId, CharacterLease, ExactActorRef, MovementLocalPosition};
use oteryn_gameplay_entities::runtime_actor_carrier::tibiadrome_modifiers::DromeModifier;
use oteryn_protocol_oteryn::attack::AttackIntentDisposition;
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
use std::time::Duration;

const RAT: &str = "oteryn:creature.rat";
/// Its only certain attack is an arrow of seven tiles; it has no melee at all.
const ARCHER: &str = "oteryn:creature.usurper_archer";
const STURDY: i64 = 100_000;
/// Diagonal to the wild rat on (2, 12) and next to the master on (2, 11).
const SUMMON_AT: MovementLocalPosition = MovementLocalPosition {
    x: 3,
    y: 11,
    floor: -7,
};

#[derive(Clone, Copy)]
enum Case {
    /// The master attacks the wild rat.
    Attack,
    /// As above, with a rat that survives: whose damage it was is told apart.
    Shares,
    /// As above with an archer, whose damage comes from its spells alone.
    Shoots,
    /// As `Shares` in a Tibiadrome wave, whose death modifier asks for the last hitter.
    Drome,
    /// The master attacks nothing; the rat is left to the summon it bites.
    Bitten,
    /// As above, with a summon that survives: every bite of a long fight counts.
    BittenLong,
    /// The master is 31 tiles away.
    Lost,
}

#[test]
fn a_summon_kills_its_masters_target_and_the_master_gets_the_kill() -> TestResult {
    run_case(async |harness| scenario(harness, Case::Attack).await)
}

#[test]
fn the_damage_of_a_summon_is_its_masters_and_marked() -> TestResult {
    run_case(async |harness| scenario(harness, Case::Shares).await)
}

#[test]
fn the_arrows_of_a_summon_are_its_masters() -> TestResult {
    run_case(async |harness| scenario(harness, Case::Shoots).await)
}

#[test]
fn a_drome_opponent_knows_the_summon_that_hit_it_last() -> TestResult {
    run_case(async |harness| scenario(harness, Case::Drome).await)
}

#[test]
fn a_wild_monster_bites_a_summon_to_death() -> TestResult {
    run_case(async |harness| scenario(harness, Case::Bitten).await)
}

#[test]
fn a_summon_stays_hurtable_in_a_long_fight() -> TestResult {
    run_case(async |harness| scenario(harness, Case::BittenLong).await)
}

#[test]
fn a_summon_too_far_from_its_master_is_gone() -> TestResult {
    run_case(async |harness| scenario(harness, Case::Lost).await)
}

async fn scenario(harness: &Harness, case: Case) -> TestResult {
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
    let active = controller.active().ok_or("active generation")?;
    let (deps, rat) = dependencies(active, &pin)?;
    let (master, session) = (deps.actor, deps.admitted.game_session_id);
    let summon = {
        let mut runtime = deps.runtime.lock().await;
        let character = CharacterId::decode(&id(41)).map_err(debug)?;
        runtime
            .bind_attacker_lease(
                master,
                session,
                CharacterLease::new(character, 1).map_err(debug)?,
            )
            .map_err(debug)?;
        let summon = runtime
            .create_companion(
                master,
                session,
                if matches!(case, Case::Shoots) {
                    ARCHER
                } else {
                    RAT
                },
                SUMMON_AT,
                None,
                None,
                0,
            )
            .map_err(debug)?;
        // The first population pass may turn the only spawn into a fiendish creature with full
        // health; it runs before the scenario sets the health it needs.
        runtime
            .drive_spawn_respawns(10_000_000, |_, _| false)
            .map_err(debug)?;
        if matches!(case, Case::Drome) {
            let selected = [DromeModifier::GoingDownWithMe, DromeModifier::Somersault];
            runtime.set_tibiadrome(master, true).map_err(debug)?;
            runtime.scale_tibiadrome_opponent(rat, 0).map_err(debug)?;
            for actor in [master, summon, rat] {
                runtime
                    .bind_tibiadrome_modifiers(actor, [5; 16], selected)
                    .map_err(debug)?;
            }
        }
        let (wild_health, summon_health) = match case {
            Case::Attack => (2, STURDY),
            Case::Bitten => (STURDY, 1),
            Case::Shares | Case::Shoots | Case::Drome | Case::BittenLong | Case::Lost => {
                (STURDY, STURDY)
            }
        };
        for (creature, health) in [(rat, wild_health), (summon, summon_health)] {
            runtime
                .set_test_creature_health(creature, health)
                .map_err(debug)?;
        }
        summon
    };
    let mut owner = deps.owner(harness, &authority);
    owner.active_generation = Some(active);
    owner.movement_cells = (deps.room.movement_cells()).into();
    owner.clock_origin -= Duration::from_secs(10);
    match case {
        Case::Attack | Case::Shares | Case::Shoots | Case::Drome => {
            let runtime = deps.runtime.lock().await;
            assert_eq!(
                owner.states.attack.lock().await.set_target(
                    &runtime,
                    Some(&deps.room),
                    master,
                    session,
                    owner.owner_now(),
                    Some(EntityRef {
                        identity: rat.placement_identity(),
                        generation: rat.actor_local_generation(),
                    }),
                    1,
                ),
                AttackIntentDisposition::Ok
            );
        }
        Case::Bitten | Case::BittenLong => {}
        Case::Lost => {
            // One pass beside its master keeps the summon.
            owner.drain_monster_melee().await;
            let mut runtime = deps.runtime.lock().await;
            assert!(runtime.live_creature_health(summon).is_some());
            let on = runtime
                .read_actor_position(summon)
                .map_err(debug)?
                .position();
            for x in (on.x - 31..2).rev() {
                let before = runtime.read_actor_position(master).map_err(debug)?;
                runtime
                    .borrow_movement_position()
                    .commit_cardinal(before, MovementLocalPosition { x, ..SUMMON_AT })
                    .map_err(debug)?;
            }
        }
    }
    if matches!(case, Case::BittenLong) {
        // A creature keeps 16 hits; the seventeenth must still land.
        let mut seen = std::collections::BTreeSet::new();
        for _ in 0..400 {
            owner.clock_origin -= Duration::from_secs(1);
            owner.drain_monster_melee().await;
            seen.insert(deps.runtime.lock().await.live_creature_health(summon));
            if seen.len() > 18 {
                break;
            }
        }
        assert!(seen.len() > 18, "only {} bites landed", seen.len());
        println!("POSTGRES_CASE_COMPLETED companion_cycle");
        return Ok(());
    }
    let ends = if matches!(
        case,
        Case::Attack | Case::Shares | Case::Shoots | Case::Drome
    ) {
        rat
    } else {
        summon
    };
    let passes = if matches!(case, Case::Lost) { 1 } else { 60 };
    let mut ended = false;
    for _ in 0..passes {
        owner.clock_origin -= Duration::from_secs(1);
        owner.drain_monster_melee().await;
        if deps
            .runtime
            .lock()
            .await
            .live_creature_health(ends)
            .is_none_or(|health| {
                health == 0
                    || matches!(case, Case::Shares | Case::Shoots | Case::Drome)
                        && i64::try_from(health).is_ok_and(|health| health < STURDY)
            })
        {
            ended = true;
            break;
        }
    }
    assert!(ended, "{passes} passes left the creature alive");

    if matches!(case, Case::Drome) {
        let runtime = deps.runtime.lock().await;
        assert_eq!(
            runtime.tibiadrome_last_hitter(rat),
            Some(summon),
            "the summon struck, not its master"
        );
        println!("POSTGRES_CASE_COMPLETED companion_cycle");
        return Ok(());
    }
    if matches!(case, Case::Shares | Case::Shoots) {
        let mut runtime = deps.runtime.lock().await;
        let health = runtime.live_creature_health(rat).ok_or("rat")?;
        let shares = runtime
            .borrow_combat_death()
            .reward_damage_shares(rat)
            .map_err(debug)?;
        let lost = u64::try_from(STURDY)? - health;
        // Bare hands of the master may have hit as well; the rest is the summon's.
        assert_eq!(shares.iter().map(|share| share.total).sum::<u64>(), lost);
        assert!(shares.iter().any(|share| share.summon > 0));
        println!("POSTGRES_CASE_COMPLETED companion_cycle");
        return Ok(());
    }
    let runtime = deps.runtime.lock().await;
    let states = owner.states.spell_states.lock().await;
    let attack = owner.states.attack.lock().await;
    let ai = &states.monster_melee.creature_ai;
    let owned: Vec<ExactActorRef> = runtime
        .player_companions()
        .into_iter()
        .map(|(actor, ..)| actor)
        .collect();
    if matches!(case, Case::Attack) {
        assert_eq!(owned, [summon]);
        assert!(ai.is_companion(summon));
        assert!(
            attack.kills().has_session(session),
            "the kill is its master's"
        );
    } else {
        assert!(owned.is_empty(), "the summon left the world, body included");
        assert!(runtime.read_actor_position(summon).is_err());
        assert_eq!(
            runtime.live_creature_health(rat),
            u64::try_from(STURDY).ok(),
            "without its master's target it bites nobody"
        );
        assert!(!attack.kills().has_session(session));
    }
    println!("POSTGRES_CASE_COMPLETED companion_cycle");
    Ok(())
}
