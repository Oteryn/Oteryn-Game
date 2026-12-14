use super::party_xp_fixtures::{self, Case};
use crate::bestiary_postgres_harness::TestResult;

#[test]
fn critical_hit_publishes_critical_effect() -> TestResult {
    party_xp_fixtures::run(Case::CriticalHit)
}

#[test]
fn fatal_hit_publishes_donor_effect() -> TestResult {
    party_xp_fixtures::run(Case::FatalHit)
}

#[test]
fn perfect_shot_publishes_donor_effect() -> TestResult {
    party_xp_fixtures::run(Case::PerfectShot)
}
