use super::super::super::{Dependencies, TestResult};
use super::super::fixture::{debug, fence};
use crate::domain::forge_creature::{ForgeCreature, slivers};
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;

#[test]
fn forge_population_waits_for_assignment_tick_then_classifies_eligible_spawns() -> TestResult {
    // Crystal 201189f8 src/config/configmanager.cpp:310,312 and
    // src/creatures/monsters/monster.cpp:2752-2773, and src/game/game.hpp:74
    // with src/game/game.cpp:623-625 for the ten-second maintenance cadence.
    let world = fence(1)?.runtime_scope.world_id();
    let (controller, pin) =
        crate::content::native_gameplay::test_support::activated_with_loot_tables(world, None);
    let native = controller
        .active()
        .and_then(|generation| generation.native_gameplay())
        .ok_or("active creature policies")?;
    let room = pin.qualified_room().clone();
    let deps = Dependencies::with_content_and_capacity(
        pin.into_channel_pin(),
        room,
        native.spell_book().clone(),
        16,
    )?;
    let mut runtime = deps.runtime.into_inner();
    native
        .install_companion_policies(&mut runtime)
        .map_err(debug)?;
    let key = "oteryn:creature.rat";
    let base_health = runtime.companion_policy(key).map_err(debug)?.maximum_health;
    runtime
        .realize_activation_spawns(vec![(
            (1..=4).map(|x| (x, 11, -7)).collect(),
            60_000,
            5_000,
            key.into(),
            u64::try_from(base_health)?,
        )])
        .map_err(debug)?;

    for (now, expected_fiends, expected_influenced) in [
        (9_999_999, 0, 0),
        (10_000_000, 3, 1),
        (19_999_999, 3, 1),
        (20_000_000, 3, 1),
    ] {
        runtime
            .drive_spawn_respawns(now, |_, _| false)
            .map_err(debug)?;
        let points = runtime.spawn_point_creatures();
        assert_eq!(points.len(), 4);
        let (mut fiends, mut influenced) = (0, 0);
        for (_, _, actor) in points {
            let snapshot = runtime
                .companion_snapshot(actor.ok_or("live rat")?)
                .map_err(debug)?;
            let percent = match snapshot.forge {
                Some(ForgeCreature::Fiendish) => {
                    fiends += 1;
                    360
                }
                Some(ForgeCreature::Influenced(tier)) => {
                    influenced += 1;
                    *([150, 165, 180, 195, 210]
                        .get(usize::from(tier.checked_sub(1).ok_or("zero tier")?))
                        .ok_or("influenced tier exceeds five")?)
                }
                None => 100,
            };
            let health = (base_health * percent + 99) / 100;
            assert_eq!((snapshot.health, snapshot.maximum_health), (health, health));
        }
        assert_eq!(
            (fiends, influenced),
            (expected_fiends, expected_influenced),
            "owner time {now}"
        );
    }
    Ok(())
}

#[test]
fn forge_reward_tiers_preserve_xp_and_wrap_at_the_dust_and_sliver_endpoints() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    // Crystal 201189f8 src/creatures/monsters/monster.cpp:747-749 and
    // src/config/configmanager.cpp:315-316. Dust endpoints use
    // data/libs/systems/exaltation_forge.lua:77-80,111-114.
    for (tier, minimum, maximum, last_roll) in [
        (1, 1, 3, 2),
        (2, 2, 6, 4),
        (3, 3, 9, 6),
        (4, 4, 12, 8),
        (5, 5, 15, 10),
    ] {
        let kind = ForgeCreature::new_influenced(tier).ok_or("influenced tier")?;
        assert_eq!(kind.experience(5), Some(5));
        assert_eq!(
            [kind.dust(0), kind.dust(last_roll), kind.dust(last_roll + 1)],
            [minimum, maximum, minimum]
        );
    }
    let kind = ForgeCreature::Fiendish;
    assert_eq!(kind.experience(5), Some(10));
    assert_eq!([kind.dust(0), kind.dust(30), kind.dust(31)], [15, 45, 15]);
    assert_eq!([slivers(0), slivers(4), slivers(5)], [3, 7, 3]);
    super::super::party_xp_fixtures::run_with_admin(
        super::super::party_xp_fixtures::Case::ForgeReplay,
        admin,
    )?;
    eprintln!(
        "POSTGRES_CASE_COMPLETED forge_reward_tiers_preserve_xp_and_wrap_at_the_dust_and_sliver_endpoints"
    );
    Ok(())
}
