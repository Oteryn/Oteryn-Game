//! Real world STEP, durable event scorecard and quest journal track.
use super::TestResult;

fn ferry_case(name: &'static str) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run(name, move || {
        let ferry = super::quest_world_callbacks_fixtures::callback("orcsoberfest/ferry")?;
        super::quest_world_callbacks_fixtures::scenario(
            name,
            ferry.selector.position.ok_or("festival approach")?,
            false,
        )
    })
}

#[test]
fn orcsoberfest_ferry_commits_and_replays_one_season_scorecard() -> TestResult {
    ferry_case("authored-orcsoberfest-ferry")
}

#[test]
fn orcsoberfest_ferry_refuses_outside_the_committed_season() -> TestResult {
    ferry_case("authored-orcsoberfest-ferry-closed")
}

#[test]
fn orcsoberfest_ferry_refuses_without_current_premium() -> TestResult {
    ferry_case("authored-orcsoberfest-ferry-free-account")
}
