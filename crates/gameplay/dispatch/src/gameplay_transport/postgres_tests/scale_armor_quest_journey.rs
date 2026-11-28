use super::TestResult;

#[test]
fn scale_armor_quest_full_journey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::scale_armor_quest_journey_fixtures::run_scale_armor()
}
