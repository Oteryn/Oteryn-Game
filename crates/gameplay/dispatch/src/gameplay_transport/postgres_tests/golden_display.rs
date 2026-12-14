use super::TestResult;
use super::house_balloon_fixtures::{Case, run_case};

#[test]
fn golden_display_use_without_commission_preserves_item_and_receipts() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    run_case(Case::Decoration(31500, 0))
}

#[test]
fn golden_display_use_after_commission_transforms_once_and_replays() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    run_case(Case::Decoration(31500, 31505))
}

#[test]
fn golden_alternate_commissioners_charge_and_inscribe_the_memorial() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("golden-alternate-commissioners", || {
        use oteryn_gameplay_quests::quest::world_callbacks::Position;
        for case in ["questpc7-golden#queen", "questpc7-golden#emperor"] {
            super::quest_world_callbacks_fixtures::scenario(
                case, Position { x: 33294, y: 31677, floor: -15 }, false,
            )?;
        }
        Ok(())
    })
}
