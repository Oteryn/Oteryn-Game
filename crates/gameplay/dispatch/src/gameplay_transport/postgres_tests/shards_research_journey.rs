use super::{TestResult, quest_world_callbacks_fixtures, shards_research_fixtures};

#[test]
fn shards_of_a_broken_moon_runs_from_sarakis_opening_to_amatis_echo() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "shards-of-a-broken-moon-full-journey",
        256 << 20,
        || {
            let name = format!(
                "{}#{}",
                shards_research_fixtures::NAME,
                shards_research_fixtures::FULL_VARIANT
            );
            quest_world_callbacks_fixtures::scenario(&name, shards_research_fixtures::START, false)
        },
    )
}

#[test]
fn marapur_research_and_rakeshs_defeat_lead_to_four_distinct_moonsilver_seals() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        shards_research_fixtures::NAME,
        256 << 20,
        || {
            quest_world_callbacks_fixtures::scenario(
                shards_research_fixtures::NAME,
                shards_research_fixtures::START,
                false,
            )
        },
    )
}

#[test]
fn tarun_opens_the_asuri_investigation_and_receives_the_aster_letter() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        shards_research_fixtures::WITHIN_TIDES,
        256 << 20,
        || {
            quest_world_callbacks_fixtures::scenario(
                shards_research_fixtures::WITHIN_TIDES,
                shards_research_fixtures::TARUN_APPROACH,
                false,
            )
        },
    )
}

#[test]
fn only_the_fourth_distinct_citadel_rune_empties_the_blessed_flask() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        shards_research_fixtures::SEALING,
        256 << 20,
        || {
            quest_world_callbacks_fixtures::scenario(
                shards_research_fixtures::SEALING,
                shards_research_fixtures::SEAL_APPROACH,
                false,
            )
        },
    )
}

#[test]
fn only_both_native_palace_hunts_open_aster_and_its_corpse_contains_the_peacock_feather()
-> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "within-the-tides-aster",
        256 << 20,
        || {
            let name = format!(
                "{}#{}",
                shards_research_fixtures::WITHIN_TIDES,
                shards_research_fixtures::ASTER_VARIANT
            );
            quest_world_callbacks_fixtures::scenario(
                &name,
                shards_research_fixtures::ASTER_APPROACH,
                false,
            )
        },
    )
}

#[test]
fn the_two_native_hand_combinations_open_marapur_and_keep_the_asuri_talisman() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "within-the-tides-marapur",
        256 << 20,
        || {
            let name = format!(
                "{}#{}",
                shards_research_fixtures::WITHIN_TIDES,
                shards_research_fixtures::MARAPUR_VARIANT
            );
            quest_world_callbacks_fixtures::scenario(
                &name,
                shards_research_fixtures::MARAPUR_APPROACH,
                false,
            )
        },
    )
}

#[test]
fn the_coastal_cure_and_three_hundred_reef_kills_unlock_timira() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "within-the-tides-coastal",
        256 << 20,
        || {
            let name = format!(
                "{}#{}",
                shards_research_fixtures::WITHIN_TIDES,
                shards_research_fixtures::COASTAL_VARIANT
            );
            quest_world_callbacks_fixtures::scenario(
                &name,
                shards_research_fixtures::COASTAL_APPROACH,
                false,
            )
        },
    )
}

#[test]
fn all_three_feathers_open_the_secret_chambers_and_the_note_unlocks_valorcrest() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "within-the-tides-secret-chambers",
        256 << 20,
        || {
            let name = format!(
                "{}#{}",
                shards_research_fixtures::WITHIN_TIDES,
                shards_research_fixtures::SECRET_VARIANT,
            );
            quest_world_callbacks_fixtures::scenario(
                &name,
                shards_research_fixtures::SECRET_APPROACH,
                false,
            )
        },
    )
}

#[test]
fn the_dragon_and_both_elementals_open_winter_bloom_and_the_swan_feather() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "within-the-tides-winter-bloom",
        256 << 20,
        || {
            let name = format!(
                "{}#{}",
                shards_research_fixtures::WITHIN_TIDES,
                shards_research_fixtures::WINTER_VARIANT
            );
            quest_world_callbacks_fixtures::scenario(
                &name,
                shards_research_fixtures::WINTER_APPROACH,
                false,
            )
        },
    )
}

#[test]
fn only_sparkling_water_and_five_separated_dark_charges_open_timira_and_earn_the_lily()
-> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "within-the-tides-timira",
        256 << 20,
        || {
            let name = format!(
                "{}#{}",
                shards_research_fixtures::WITHIN_TIDES,
                super::timira_fixtures::VARIANT,
            );
            quest_world_callbacks_fixtures::scenario(
                &name,
                super::timira_fixtures::ENTRY_APPROACH,
                false,
            )
        },
    )
}

#[test]
fn both_timira_chests_appear_after_their_crystals_and_pay_once_in_the_trial() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() { return Ok(()); }
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack("within-the-tides-timira-bonus", 256 << 20, || {
        let name = format!("{}#{}", shards_research_fixtures::WITHIN_TIDES, super::timira_fixtures::BONUS_VARIANT);
        quest_world_callbacks_fixtures::scenario(&name, super::timira_fixtures::ENTRY_APPROACH, false)
    })
}

#[test]
fn timiras_water_rooms_replace_nagas_and_clear_the_previous_wave_at_the_passage() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "within-the-tides-timira-waves",
        256 << 20,
        || {
            let name = format!(
                "{}#{}",
                shards_research_fixtures::WITHIN_TIDES,
                super::timira_fixtures::WAVES_VARIANT,
            );
            quest_world_callbacks_fixtures::scenario(
                &name,
                super::timira_fixtures::ENTRY_APPROACH,
                false,
            )
        },
    )
}

#[test]
fn nihakas_omens_open_kusumas_room_and_only_her_defeat_earns_the_wedding_reward() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "within-the-tides-nihaka",
        256 << 20,
        || {
            let name = format!(
                "{}#{}",
                shards_research_fixtures::WITHIN_TIDES,
                super::nihaka_fixtures::VARIANT,
            );
            quest_world_callbacks_fixtures::scenario(&name, super::nihaka_fixtures::START, false)
        },
    )
}

#[test]
fn three_mountain_offerings_reveal_the_stolen_eggs_and_saraki_credits_an_earlier_timira_defeat()
-> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "within-the-tides-mountainous",
        256 << 20,
        || {
            let name = format!(
                "{}#{}",
                shards_research_fixtures::WITHIN_TIDES,
                super::mountainous_fixtures::VARIANT,
            );
            quest_world_callbacks_fixtures::scenario(&name, super::mountainous_fixtures::START, false)
        },
    )
}

#[test]
fn magnolia_revives_once_then_the_native_escape_earns_amatis_echo() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "moonsnow-magnolia-escape",
        256 << 20,
        || {
            let name = format!(
                "{}#{}",
                shards_research_fixtures::NAME,
                super::magnolia_fixtures::VARIANT,
            );
            quest_world_callbacks_fixtures::scenario(
                &name,
                super::magnolia_fixtures::START,
                false,
            )
        },
    )
}

#[test]
fn the_repaired_observatory_accepts_three_distinct_night_constellations() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack("within-the-tides-observatory", 256 << 20, || {
        let name = format!("{}#{}", shards_research_fixtures::WITHIN_TIDES, super::observatory_fixtures::VARIANT);
        quest_world_callbacks_fixtures::scenario(&name, super::observatory_fixtures::START, false)
    })
}

#[test]
fn candra_accepts_the_native_seashell_pearl_and_thawed_blessed_water() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "within-the-tides-lovers",
        256 << 20,
        || {
            let name = format!("{}#{}", shards_research_fixtures::WITHIN_TIDES, super::lovers_fixtures::VARIANT);
            quest_world_callbacks_fixtures::scenario(&name, super::lovers_fixtures::START, false)
        },
    )
}

#[test]
fn timira_returns_as_a_peaceful_npc_and_releases_her_arena_after_one_minute() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "within-the-tides-timira-ending",
        256 << 20,
        || {
            let name = format!(
                "{}#{}", shards_research_fixtures::WITHIN_TIDES, super::timira_fixtures::ENDING_VARIANT,
            );
            quest_world_callbacks_fixtures::scenario(
                &name, super::timira_fixtures::CRYSTAL_APPROACH, false,
            )
        },
    )
}

#[test]
fn ordinary_timira_water_dirties_the_bucket_and_cannot_charge_the_shattered_crystal() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "within-the-tides-timira-shore",
        256 << 20,
        || {
            let name = format!(
                "{}#{}",
                shards_research_fixtures::WITHIN_TIDES,
                super::timira_fixtures::SHORE_VARIANT,
            );
            quest_world_callbacks_fixtures::scenario(
                &name,
                super::timira_fixtures::SHORE_APPROACH,
                false,
            )
        },
    )
}

#[test]
fn timiras_party_shares_fifteen_pours_ten_charges_both_chests_and_one_boss() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "within-the-tides-timira-party",
        256 << 20,
        || {
            let name = format!(
                "{}#{}",
                shards_research_fixtures::WITHIN_TIDES,
                super::timira_fixtures::PARTY_VARIANT
            );
            quest_world_callbacks_fixtures::scenario(
                &name,
                super::timira_fixtures::ENTRY_APPROACH,
                false,
            )
        },
    )
}

#[test]
fn curing_the_beavers_leads_to_timiras_two_chests_and_one_lily() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "within-the-tides-coast-to-timira",
        256 << 20,
        || {
            let name = format!("{}#{}", shards_research_fixtures::WITHIN_TIDES,
                shards_research_fixtures::COASTAL_TIMIRA_VARIANT);
            quest_world_callbacks_fixtures::scenario(
                &name, shards_research_fixtures::COASTAL_APPROACH, false,
            )
        },
    )
}
