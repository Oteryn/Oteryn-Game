#[test]
fn m09_gathering_wire_mutates_corpse_and_grants_inventory_once() -> TestResult {
    run_gathering(5908, 5969, Some(4012), Some(5878), true)
}
#[test]
fn m09_gathering_wire_failed_skinning_marks_corpse() -> TestResult {
    run_gathering(5908, 5969, Some(4012), None, true)
}
#[test]
fn m09_gathering_wire_marble_tier_removes_rock_and_grants_figurine() -> TestResult {
    run_gathering(5908, 10426, None, Some(10428), true)
}
#[test]
fn cach1_final_marble_sculpture_grants_marblelous_and_marble_madness() -> TestResult {
    run_gathering(5908, 10426, None, Some(10429), true)
}
#[test]
fn cach1_final_ice_sculpture_grants_ice_sculptor_and_cold_as_ice() -> TestResult {
    run_gathering(5908, 7445, Some(7446), None, true)
}
#[test]
fn cach1_blessed_stake_finishes_ice_and_grants_both_achievements() -> TestResult {
    run_gathering(5942, 7445, Some(7446), None, true)
}
#[test]
fn cach1_blessed_stake_finishes_marble_and_grants_both_achievements() -> TestResult {
    run_gathering(5942, 10426, None, Some(10429), true)
}
#[test]
fn cach1_ice_sculpture_admits_the_third_stage_without_an_award() -> TestResult {
    run_gathering(5908, 7442, Some(7444), None, true)
}
#[test]
fn cach1_ice_sculpture_admits_the_fourth_stage_without_an_award() -> TestResult {
    run_gathering(5908, 7444, Some(7445), None, true)
}
#[test]
fn m09_gathering_wire_dusting_grants_demon_dust() -> TestResult {
    run_gathering(5942, 5995, Some(4098), Some(5906), true)
}
#[test]
fn m09_gathering_wire_ice_sculpture_stays_on_map() -> TestResult {
    run_gathering(5908, 7441, Some(7442), None, true)
}
#[test]
fn m09_gathering_wire_failed_ice_removes_block() -> TestResult {
    run_gathering(5942, 7441, None, None, true)
}
#[test]
fn m09_gathering_wire_ice_hole_catches_rare_fish() -> TestResult {
    run_gathering(3483, 7236, Some(7237), Some(7158), true)
}

#[test]
fn m09_gathering_wire_mechanical_sewer_water_reaches_complete_classifier() -> TestResult {
    run_gathering(9306, 4597, Some(4609), Some(9307), true)
}
#[test]
fn mechanical_sewer_plain_miss_does_not_recheck_trade_custody() -> TestResult {
    run_gathering_at(
        9306, 4597, Some(4597), None, false, true, SculptureSetup::SewerMiss,
    )
}

#[test]
fn mechanical_sewer_shock_costs_health_and_applies_temporary_outfit_once() -> TestResult {
    run_gathering_at(
        9306,
        4597,
        Some(4597),
        None,
        false,
        true,
        SculptureSetup::SewerShock,
    )
}
#[test]
fn mechanical_sewer_shock_restores_the_preexisting_outfit() -> TestResult {
    run_gathering_at(
        9306,
        4597,
        Some(4597),
        None,
        false,
        true,
        SculptureSetup::SewerShockWithPriorOutfit,
    )
}
#[test]
fn fishing_use_route_missing_mechanical_nail_never_trains() -> TestResult {
    run_gathering_at(
        9306,
        4597,
        Some(4597),
        None,
        false,
        true,
        SculptureSetup::MissingBait,
    )
}

#[test]
fn offered_fishing_bait_refuses_before_training_or_debit() -> TestResult {
    run_gathering_at(3483, 7236, None, None, false, false, SculptureSetup::OfferedBait)
}

#[test]
fn m09_gathering_wire_mechanical_water_outside_sewers_returns_nothing_to_use() -> TestResult {
    run_gathering_at(
        9306,
        4597,
        Some(4597),
        None,
        false,
        false,
        SculptureSetup::Base,
    )
}
#[test]
fn mechanical_water_outside_sewers_catches_fish_with_worm() -> TestResult {
    run_gathering_at(9306, 4597, Some(4609), Some(3578), true, false, SculptureSetup::Base)
}

#[test]
fn m09_gathering_wire_failed_catch_keeps_hole_and_bait() -> TestResult {
    run_gathering(3483, 7236, Some(7236), None, false)
}

#[test]
fn p11_ice_fishing_second_rare_species_grants_exquisite_taste() -> TestResult {
    run_gathering(3483, 7236, Some(7237), Some(3580), true)
}
#[test]
fn p11_ice_fishing_third_rare_species_grants_exquisite_taste() -> TestResult {
    run_gathering(3483, 7236, Some(7237), Some(7159), true)
}
#[test]
fn p11_ice_fishing_common_fish_counts_here_fishy_fishy() -> TestResult {
    run_gathering(3483, 7236, Some(7237), Some(3578), true)
}
#[test]
fn p11_mechanical_ice_fishing_grants_exquisite_taste() -> TestResult {
    run_gathering(9306, 7236, Some(7237), Some(7158), true)
}
#[test]
fn p11_failed_dusting_marks_corpse_without_advancing_ashes_to_dust() -> TestResult {
    run_gathering(5942, 5995, Some(4098), None, true)
}

#[test]
fn review_carried_ice_consumes_the_material_without_minting() -> TestResult {
    for tool in [5942, 5908] {
        for (before, after) in [(7441, 7442), (7442, 7444), (7444, 7445), (7445, 7446)] {
            run_gathering_at(
                tool,
                before,
                Some(after),
                None,
                true,
                false,
                SculptureSetup::Carried,
            )?;
        }
        run_gathering_at(
            tool,
            10426,
            None,
            Some(10429),
            true,
            false,
            SculptureSetup::Carried,
        )?;
    }
    Ok(())
}

#[test]
fn review_all_marble_tiers_keep_the_sculptor_inscription() -> TestResult {
    for tool in [5908, 5942] {
        for figurine in [10427, 10428, 10429] {
            run_gathering(tool, 10426, None, Some(figurine), true)?;
        }
    }
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SculptureSetup {
    AuthoredDesert,
    RiverTerrain,
    RiverRetired,
    SewerMiss,
    SewerShock,
    SewerShockWithPriorOutfit,
    ShimmerCoolingDown,
    ShimmerCooldownExpired,
    Base,
    MissingBait,
    OfferedBait,
    Carried,
    NestedMaterial,
    FullBackpackNestedMaterial,
    FullBackpackNestedDropped,
    FullBackpackNestedTerrain,
    ObtainBag,
    ConfiguredObtain,
    FullBackpackQuiver,
    FullBackpackConfiguredQuiver,
    FullBackpackDirectMaterial,
    NestedTool,
    Dropped,
    DroppedIceLostAck,
    FullBackpack,
    Overweight,
    Offered,
}

#[test]
fn review_nested_sculpture_material_commits() -> TestResult {
    run_gathering_at(
        5908,
        10426,
        None,
        Some(10429),
        true,
        false,
        SculptureSetup::NestedMaterial,
    )
}

#[test]
fn review_sculpture_prefers_configured_obtain_container() -> TestResult {
    run_gathering_at(
        5908,
        10426,
        None,
        Some(10429),
        true,
        false,
        SculptureSetup::ConfiguredObtain,
    )
}

#[test]
fn review_sculpture_skips_configured_quiver_before_dropping() -> TestResult {
    run_gathering_at(
        5942,
        10426,
        None,
        Some(10429),
        true,
        false,
        SculptureSetup::FullBackpackConfiguredQuiver,
    )
}

#[test]
fn review_full_backpack_nested_marble_uses_nested_space() -> TestResult {
    for tool in [5908, 5942] {
        for setup in [
            SculptureSetup::FullBackpackNestedMaterial,
            SculptureSetup::FullBackpackNestedDropped,
            SculptureSetup::FullBackpackNestedTerrain,
        ] {
            run_gathering_at(tool, 10426, None, Some(10429), true, false, setup)?;
        }
    }
    Ok(())
}

#[test]
fn review_marble_prefers_assigned_obtain_bag() -> TestResult {
    run_gathering_at(
        5908,
        10426,
        None,
        Some(10429),
        true,
        false,
        SculptureSetup::ObtainBag,
    )
}

#[test]
fn review_marble_skips_ammunition_only_quiver() -> TestResult {
    run_gathering_at(
        5908,
        10426,
        None,
        Some(10429),
        true,
        false,
        SculptureSetup::FullBackpackQuiver,
    )
}

#[test]
fn review_full_backpack_direct_marble_drops_figurine() -> TestResult {
    for tool in [5908, 5942] {
        run_gathering_at(
            tool,
            10426,
            None,
            Some(10429),
            true,
            false,
            SculptureSetup::FullBackpackDirectMaterial,
        )?;
    }
    Ok(())
}

#[test]
fn review_nested_sculpture_tool_commits() -> TestResult {
    run_gathering_at(
        5942,
        10426,
        None,
        Some(10429),
        true,
        false,
        SculptureSetup::NestedTool,
    )
}

#[test]
fn review_dropped_sculpture_material_commits() -> TestResult {
    run_gathering_at(
        5942,
        10426,
        None,
        Some(10429),
        true,
        false,
        SculptureSetup::Dropped,
    )
}

#[test]
fn dropped_ice_browse_reconciles_lost_sculpture_ack() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    run_gathering_at(
        5908,
        7441,
        Some(7442),
        None,
        true,
        false,
        SculptureSetup::DroppedIceLostAck,
    )
}

#[test]
fn review_full_backpack_sculpture_drops_figurine() -> TestResult {
    run_gathering_at(
        5908,
        10426,
        None,
        Some(10429),
        true,
        false,
        SculptureSetup::FullBackpack,
    )
}

#[test]
fn review_overweight_sculpture_drops_figurine() -> TestResult {
    run_gathering_at(
        5942,
        10426,
        None,
        Some(10429),
        true,
        false,
        SculptureSetup::Overweight,
    )
}

#[test]
fn review_offered_sculpture_material_is_refused() -> TestResult {
    run_gathering_at(
        5942,
        10426,
        None,
        Some(10429),
        true,
        false,
        SculptureSetup::Offered,
    )
}

fn run_gathering(
    tool: u16,
    target: u16,
    after: Option<u16>,
    yield_item: Option<u16>,
    committed: bool,
) -> TestResult {
    run_gathering_at(
        tool,
        target,
        after,
        yield_item,
        committed,
        true,
        SculptureSetup::Base,
    )
}

fn run_gathering_at(
    tool: u16,
    target: u16,
    after: Option<u16>,
    yield_item: Option<u16>,
    committed: bool,
    in_sewers: bool,
    setup: SculptureSetup,
) -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    let started = std::time::Instant::now();
    std::thread::Builder::new()
        .stack_size(if matches!(setup, SculptureSetup::MissingBait) {
            64 << 20
        } else {
            256 << 20
        })
        .spawn(move || {
            gathering_scenario(tool, target, after, yield_item, committed, in_sewers, setup)
                .map_err(|e| e.to_string())
        })?
        .join()
        .map_err(|_| "gathering e2e panic")??;
    eprintln!(
        "M09_PG_CASE_EXECUTED tool={tool} target={target} yield={yield_item:?} elapsed_ms={}",
        started.elapsed().as_millis()
    );
    Ok(())
}
