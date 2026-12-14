use super::TestResult;
use super::kill_reward_e2e_fixtures::{scenario_thread, scenario_with_creature_charmed};

#[test]
fn f_w13_replaying_boosted_death_settles_xp_and_loot_once() -> TestResult {
    const NAME: &str = "f_w13_replaying_boosted_death_settles_xp_and_loot_once";
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run(NAME, || {
        // https://tibia.fandom.com/wiki/Boosted_Creature documents double XP and loot.
        // The fixture replays the captured death through the kill router and verifies
        // that the XP receipt, corpse receipt and ordered corpse contents settle once.
        scenario_with_creature_charmed(
            None,
            false,
            None,
            false,
            false,
            false,
            (None, None, Some("creature")),
        )
    })?;
    eprintln!("POSTGRES_CASE_COMPLETED {NAME}");
    Ok(())
}
