use super::fixture::{Harness, debug, fence};
use super::{Dependencies, TestResult, prepare_current_session, reset};
use crate::foundation::MovementLocalPosition;
use oteryn_gameplay_combat::{creature_auto_attack::AttackFacts, hazard::incoming_damage};
use oteryn_gameplay_encounters::bosses::hazard_primal::primal_menace_think::{
    PrimalMenaceEffect, PrimalMenaceThinkFacts, PrimalMenaceThinkOwner, WaveKind,
};
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;

#[test]
fn f_w10_crystal_beast_waves_follow_the_low_and_high_hazard_cadences() -> TestResult {
    let position = MovementLocalPosition {
        x: 33558,
        y: 32759,
        floor: 15,
    };
    // Crystal 201189f8 data-global/monster/quests/primal_ordeal_quest/the_primal_menace.lua:156-206.
    // At half health, the interval includes five missing-health tenths. A low roll yields three
    // beasts at Hazard 1. The high roll at Hazard 12 is capped at six.
    for (levels, sign, count, interval) in [([12, 1], 0, 3, 26_710), ([12, 12], 999_999, 6, 22_619)]
    {
        let mut facts = PrimalMenaceThinkFacts {
            position,
            now_ms: 1_000,
            health: 200_000,
            max_health: 400_000,
            damage_map_levels: &levels,
        };
        let mut owner = PrimalMenaceThinkOwner::default();
        let mut draws = [999_999, sign].into_iter().chain(std::iter::repeat(0));
        let mut tick = |owner: &mut PrimalMenaceThinkOwner, facts: &PrimalMenaceThinkFacts<'_>| {
            owner
                .think(
                    facts,
                    || draws.next().unwrap_or_default(),
                    |_| true,
                    |_| None,
                )
                .map_err(|error| format!("{error:?}"))
        };
        assert!(tick(&mut owner, &facts)?.is_empty());
        facts.now_ms = 11_000;
        assert!(
            tick(&mut owner, &facts)?.is_empty(),
            "Crystal uses a strict deadline"
        );
        facts.now_ms = 12_000;
        let at = position;
        let expected = [
            PrimalMenaceEffect::SpawnSparkle {
                position: at,
                at_ms: 13_000,
            },
            PrimalMenaceEffect::SpawnSparkle {
                position: at,
                at_ms: 14_000,
            },
            PrimalMenaceEffect::SpawnSparkle {
                position: at,
                at_ms: 15_000,
            },
            PrimalMenaceEffect::ScheduledSpawn {
                kind: WaveKind::Beast,
                position: at,
                at_ms: 15_000,
            },
        ]
        .repeat(count);
        assert_eq!(tick(&mut owner, &facts)?, expected);
        assert_eq!(owner.next_waves_ms().0, 12_000 + interval);
        assert!(
            tick(&mut owner, &facts)?.is_empty(),
            "the same callback cannot schedule twice"
        );
    }
    Ok(())
}

#[test]
fn f_w10_crystal_hazard_damage_rounds_critical_before_the_level_bonus() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(damage_scenario)
}

async fn damage_scenario(admin: String) -> TestResult {
    reset();
    let h = Harness::create_with_admission_seed(admin, "f_w10_crystal_damage", true, false).await?;
    prepare_current_session(&h).await?;
    let world = fence(1)?.runtime_scope.world_id();
    let (controller, pin) =
        crate::content::native_gameplay::test_support::activated_with_loot_tables(world, None);
    let native = controller
        .active()
        .and_then(|generation| generation.native_gameplay())
        .ok_or("native creature policies")?;
    let room = pin.qualified_room().clone();
    let deps = Dependencies::with_content_and_capacity(
        pin.into_channel_pin(),
        room,
        native.spell_book().clone(),
        8,
    )?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let owner = deps.owner(&h, &authority);
    deps.initialize(&owner).await;
    assert!(owner.admit_hazard(deps.admitted).await);
    {
        let mut runtime = owner.runtime.lock().await;
        let session = deps.admitted.game_session_id;
        let player = deps.actor;
        let position = MovementLocalPosition {
            x: 33502,
            y: 32740,
            floor: 13,
        };
        runtime
            .initialize_pinned_test_position(player, position)
            .map_err(debug)?;
        runtime
            .install_hazard_world_frame(player, session, "oteryn:frame/world-bundle-v3")
            .map_err(debug)?;
        native
            .install_companion_policies(&mut runtime)
            .map_err(debug)?;
        let key = oteryn_gameplay_content::content::bosses::primal_closure::PRIMAL_MENACE_KEY;
        let policy = runtime.companion_policy(key).map_err(debug)?;
        let adjacent = MovementLocalPosition {
            x: position.x + 1,
            ..position
        };
        let monster = runtime
            .admit_encounter_actor(key, policy.maximum_health, adjacent)
            .map_err(debug)?;
        runtime
            .install_creature_policy(monster, key)
            .map_err(debug)?;
        let hit = AttackFacts {
            issuer: monster,
            target: player,
            session,
            revision: 1,
            visible: true,
            issuer_pz: false,
            target_pz: false,
            issuer_protected: false,
            target_protected: false,
            defense: 0,
            armor: 0,
            player_level: 1,
            reference_level_party_lowest: None,
        };
        // Crystal 201189f8 player.cpp:5492-5511 rounds the critical and the
        // ordinary boost separately. Canary config.lua.dist:225-237 pins 2% per level.
        for (level, ordinary, critical) in [(1, 104, 156), (12, 126, 193)] {
            runtime
                .install_hazard_level(player, session, level)
                .map_err(debug)?;
            let hit_normal =
                incoming_damage(&runtime, &hit, 101, 999_999, 0, false).map_err(debug)?;
            assert_eq!((hit_normal.amount, hit_normal.critical), (ordinary, false));
            let hit_critical = incoming_damage(&runtime, &hit, 101, 0, 0, false).map_err(debug)?;
            assert_eq!(
                (hit_critical.amount, hit_critical.critical),
                (critical, true)
            );
        }
    }
    drop(owner);
    drop(authority);
    drop(seal);
    h.cleanup().await?;
    println!(
        "POSTGRES_CASE_COMPLETED f_w10_crystal_hazard_damage_rounds_critical_before_the_level_bonus"
    );
    Ok(())
}
