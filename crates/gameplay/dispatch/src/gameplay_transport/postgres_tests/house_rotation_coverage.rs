use super::TestResult;
use super::house_balloon_fixtures::{Case, run_case};

#[test]
fn w18_house_standing_mirror_rotates_and_replays() -> TestResult {
    run_case(Case::Decoration(2453, 2454))
}

#[test]
fn w18_house_blue_headboard_rotates_and_replays() -> TestResult {
    run_case(Case::Decoration(32473, 32491))
}
