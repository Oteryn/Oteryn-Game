use super::{TestResult, classic_quest_native_fixtures};

#[test]
fn mad_mage_room_access_to_claim_and_reload() -> TestResult {
    classic_quest_native_fixtures::run("mad-mage")
}

#[test]
fn minotaur_leather_access_to_claim_and_reload() -> TestResult {
    classic_quest_native_fixtures::run("minotaur-leather")
}

#[test]
fn mintwallin_cyclops_access_to_claim_and_reload() -> TestResult {
    classic_quest_native_fixtures::run("mintwallin")
}

#[test]
fn nightmare_teddy_access_to_claim_and_reload() -> TestResult {
    classic_quest_native_fixtures::run("nightmare-teddy")
}
