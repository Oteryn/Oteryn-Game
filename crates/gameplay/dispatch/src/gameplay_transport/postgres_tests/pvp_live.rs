//! Existing admitted-session transport -> PvP rules -> PostgreSQL -> result bytes and reload.
use super::pvp_live_fixtures::{scenario};

use super::TestResult;

#[test]
fn pvp_live_wire_melee_spell_death_replay_and_reload() -> TestResult {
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
    super::item_look_fixtures::large_stack(|| scenario(6))
}

#[test]
fn pvp_expert_wire_modes_reach_melee_and_spell_checker() -> TestResult {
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
    super::item_look_fixtures::large_stack(|| scenario(15))
}

#[test]
fn pvp_paid_splash_survives_a_later_unknown_shot() -> TestResult {
    super::item_look_fixtures::large_stack(|| scenario(16))
}

#[test]
fn pvp_paid_splash_diamond_shares_leech_with_player() -> TestResult {
    super::item_look_fixtures::large_stack(|| scenario(17))
}

#[test]
fn pvp_paid_splash_life_leeches_from_off_target_bounty() -> TestResult {
    super::item_look_fixtures::large_stack(|| scenario(18))
}

#[test]
fn pvp_paid_splash_releases_runtime_during_projectile_and_harm_reads() -> TestResult {
    super::item_look_fixtures::large_stack(|| scenario(19))
}

#[test]
fn pvp_paid_splash_releases_runtime_during_payment_and_harm_reads() -> TestResult {
    super::item_look_fixtures::large_stack(|| scenario(20))
}

#[test]
fn pvp_paid_splash_target_turn_during_payment() -> TestResult {
    super::item_look_fixtures::large_stack(|| scenario(21))
}

#[test]
fn pvp_paid_splash_secure_mode_during_harm() -> TestResult {
    super::item_look_fixtures::large_stack(|| scenario(22))
}

#[test]
fn pvp_paid_splash_retries_contended_harm() -> TestResult {
    super::item_look_fixtures::large_stack(|| scenario(23))
}

#[test]
fn pvp_paid_splash_retries_busy_legality() -> TestResult {
    super::item_look_fixtures::large_stack(|| scenario(24))
}

#[test]
fn pvp_paid_splash_ignores_outer_ring_departure() -> TestResult {
    super::item_look_fixtures::large_stack(|| scenario(25))
}

#[test]
fn pvp_paid_splash_cleared_target_during_harm() -> TestResult {
    super::item_look_fixtures::large_stack(|| scenario(26))
}

#[test]
fn pvp_paid_splash_lethal_primary_keeps_player_impact() -> TestResult {
    super::item_look_fixtures::large_stack(|| scenario(32))
}

#[test]
fn pvp_paid_splash_refusal_before_payment_preserves_ammo() -> TestResult {
    super::item_look_fixtures::large_stack(|| scenario(33))
}

#[test]
fn pvp_paid_splash_committing_hit_accepts_stop_and_secure_mode() -> TestResult {
    super::item_look_fixtures::large_stack(|| scenario(34))
}

#[test]
fn pvp_refused_melee_preserves_defender_block() -> TestResult {
    super::item_look_fixtures::large_stack(|| scenario(35))
}

#[test]
fn pvp_marked_cleave_bystander_is_excluded_by_live_secure_mode() -> TestResult {
    super::item_look_fixtures::large_stack(|| scenario(36))
}

#[test]
fn pvp_paid_splash_primary_refusal_keeps_marked_secondary() -> TestResult {
    super::item_look_fixtures::large_stack(|| scenario(37))
}

#[test]
fn pvp_paid_splash_reproves_secure_mode_at_ammo_commit() -> TestResult {
    super::item_look_fixtures::large_stack(|| scenario(40))
}

#[test]
fn pvp_paid_splash_reproves_trade_at_harm_commit() -> TestResult {
    super::item_look_fixtures::large_stack(|| scenario(41))
}

#[test]
fn pvp_paid_splash_reproves_encounter_at_ammo_commit() -> TestResult {
    super::item_look_fixtures::large_stack(|| scenario(42))
}

#[test]
fn pvp_paid_splash_target_selection_reproves_secure_mode() -> TestResult {
    super::item_look_fixtures::large_stack(|| scenario(43))
}

#[test]
fn pvp_paid_splash_target_selection_retries_admission_contention() -> TestResult {
    super::item_look_fixtures::large_stack(|| scenario(44))
}

#[test]
fn pvp_paid_splash_wand_reproves_trade_before_spending_mana() -> TestResult {
    super::item_look_fixtures::large_stack(|| scenario(45))
}

#[test]
fn pvp_paid_splash_target_selection_cannot_overwrite_stop() -> TestResult {
    super::item_look_fixtures::large_stack(|| scenario(46))
}

#[test]
fn pvp_melee_reproves_trade_before_spending_defender_block() -> TestResult {
    super::item_look_fixtures::large_stack(|| scenario(47))
}

#[test]
fn pvp_paid_splash_departed_retaliation_ally_preserves_ammo() -> TestResult {
    super::item_look_fixtures::large_stack(|| scenario(38))
}

#[test]
fn pvp_lethal_cleave_primary_keeps_player_impact() -> TestResult {
    super::item_look_fixtures::large_stack(|| scenario(39))
}

#[test]
fn pvp_live_ammo_reproves_expiring_white_skull() -> TestResult {
    super::item_look_fixtures::large_stack(|| scenario(48))
}

#[test]
fn pvp_live_wand_reproves_expiring_white_skull() -> TestResult {
    super::item_look_fixtures::large_stack(|| scenario(49))
}

#[test]
fn pvp_live_selection_reproves_expiring_white_skull() -> TestResult {
    super::item_look_fixtures::large_stack(|| scenario(50))
}

#[test]
fn pvp_live_burst_leech_excludes_switch_held_player() -> TestResult {
    super::item_look_fixtures::large_stack(|| scenario(51))
}

#[test]
fn pvp_live_diamond_leech_excludes_invisible_player() -> TestResult {
    super::item_look_fixtures::large_stack(|| scenario(52))
}

#[test]
fn pvp_live_cancelled_impact_does_not_stall_new_pve_target() -> TestResult {
    super::item_look_fixtures::large_stack(|| scenario(53))
}

#[test]
fn pvp_live_rechecks_cancelled_lineage_when_qualification_is_busy() -> TestResult {
    super::item_look_fixtures::large_stack(|| scenario(54))
}

#[test]
fn pvp_live_restages_paid_hit_after_black_skull_expires() -> TestResult {
    super::item_look_fixtures::large_stack(|| scenario(55))
}

#[test]
fn pvp_live_selection_accepts_uncertain_white_skull_in_red_fist() -> TestResult {
    super::item_look_fixtures::large_stack(|| scenario(56))
}

#[test]
fn pvp_live_selection_reproves_guild_membership() -> TestResult {
    super::item_look_fixtures::large_stack(|| scenario(57))
}

#[test]
fn pvp_live_ammo_reproves_guild_membership() -> TestResult {
    super::item_look_fixtures::large_stack(|| scenario(58))
}

#[test]
fn pvp_live_blast_leech_reproves_guild_membership() -> TestResult {
    super::item_look_fixtures::large_stack(|| scenario(59))
}

#[test]
fn pvp_live_selection_allows_unrelated_guild_write() -> TestResult {
    super::item_look_fixtures::large_stack(|| scenario(60))
}
