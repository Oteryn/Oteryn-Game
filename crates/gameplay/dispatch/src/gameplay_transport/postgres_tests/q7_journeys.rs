use super::{TestResult, q7_journey_fixtures};

#[test]
fn throwing_star_access_to_claim_and_reload() -> TestResult {
    q7_journey_fixtures::run("throwing-star")
}

#[test]
fn time_ring_access_to_three_claims_and_reload() -> TestResult {
    q7_journey_fixtures::run("time-ring")
}

#[test]
fn troll_cave_access_to_chosen_claim_and_reload() -> TestResult {
    q7_journey_fixtures::run("troll-cave")
}

#[test]
fn wedding_ring_access_to_both_claims_and_reload() -> TestResult {
    q7_journey_fixtures::run("wedding-ring")
}
