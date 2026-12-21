//! Existing admitted-session transport -> PvP rules -> PostgreSQL -> result bytes and reload.
use super::pvp_live_fixtures::{CHANGE_IMPACT_MODES, SOUL_WAR_PEER, scenario};

use super::TestResult;

#[test]
fn pvp_live_wire_melee_spell_death_replay_and_reload() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::item_look_fixtures::large_stack(|| scenario(2))
}
#[test]
fn pvp_live_optional_world_refuses_player_harm_without_durable_writes() -> TestResult {
    super::item_look_fixtures::large_stack(|| scenario(1))
}

#[test]
fn pvp_live_protection_zone_refuses_player_harm() -> TestResult {
    super::item_look_fixtures::large_stack(|| scenario(4))
}
#[test]
fn pvp_live_no_pvp_tile_refuses_player_harm() -> TestResult {
    super::item_look_fixtures::large_stack(|| scenario(5))
}

#[test]
fn pvp_live_bundle_melee_spell_death_replay_and_reload() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::item_look_fixtures::large_stack(|| scenario(6))
}

#[test]
fn pvp_expert_wire_modes_reach_melee_and_spell_checker() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::item_look_fixtures::large_stack(|| scenario(7))
}
#[test]
fn pvp_expert_hardcore_locks_red_fist() -> TestResult {
    super::item_look_fixtures::large_stack(|| scenario(8))
}
#[test]
fn pvp_expert_unselected_capability_refuses_command_and_sends_no_domain() -> TestResult {
    super::item_look_fixtures::large_stack(|| scenario(9))
}
#[test]
fn pvp_expert_black_skull_switching_and_session_fences() -> TestResult {
    super::item_look_fixtures::large_stack(|| scenario(10))
}
#[test]
fn pvp_expert_wire_modes_reach_distance_checker() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::item_look_fixtures::large_stack(|| scenario(11))
}
#[test]
fn pvp_expert_optional_world_ignores_expert_choice() -> TestResult {
    super::item_look_fixtures::large_stack(|| scenario(12))
}

#[test]
fn pvp_expert_white_hand_reads_party_and_guild_aggressors() -> TestResult {
    super::item_look_fixtures::large_stack(|| scenario(13))
}

#[test]
fn pvp_poison_arrow_joins_the_reconciled_hit() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::item_look_fixtures::large_stack(|| scenario(15))
}

#[test]
fn pvp_paid_splash_survives_a_later_unknown_shot() -> TestResult {
    super::item_look_fixtures::large_stack(|| scenario(16))
}


#[test]
fn pvp_reconciliation_runtime_wait_leaves_the_durability_holder_ready() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::item_look_fixtures::large_stack(|| scenario(26))
}

#[test]
fn pvp_expert_party_friendly_fire_requires_a_current_common_enemy() -> TestResult {
    super::item_look_fixtures::large_stack(|| scenario(27))
}

#[test]
fn ordinary_spell_protects_party_summon_but_can_hit_unrelated_summon() -> TestResult {
    super::item_look_fixtures::large_stack(|| scenario(28))
}

#[test]
fn pvp_live_energy_beam_casts_outside_protection_without_a_stance() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::item_look_fixtures::large_stack(|| scenario(super::pvp_live_fixtures::ENERGY_BEAM_WITHOUT_STANCE))
}

#[test]
fn pvp_live_selection_allows_unrelated_guild_write() -> TestResult {
    super::item_look_fixtures::large_stack(|| scenario(60))
}

#[test]
fn pvp_queued_impact_rechecks_modes_after_payment() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::item_look_fixtures::large_stack(|| scenario(CHANGE_IMPACT_MODES))
}

#[test]
fn retrying_pvp_impact_preserves_unrelated_soul_war_source_read() -> TestResult {
    super::item_look_fixtures::large_stack(|| scenario(SOUL_WAR_PEER))
}
