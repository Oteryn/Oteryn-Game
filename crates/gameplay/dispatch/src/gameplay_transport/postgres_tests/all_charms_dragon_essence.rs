//! A real dragon spell dispatch through the charm harness publishes the essence health pool.
use super::TestResult;
use super::all_charms_outgoing::scenario;

#[test]
fn first_dragon_spell_dispatch_publishes_the_entire_essence_health_pool_postgres() -> TestResult {
    scenario(true, "linked_dragon_essence", 3)
}

#[test]
fn fully_resisted_native_fire_wave_starts_combat() -> TestResult {
    scenario(true, "fire_resisted", 3)
}
