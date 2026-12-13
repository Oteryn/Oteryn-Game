//! One character walks under Shadowthorn to the heaven blossom barrel.
use super::{TestResult, classic_quest_native_fixtures};

#[test]
fn heaven_blossom_from_shadowthorn_through_blossom_barrel() -> TestResult {
    classic_quest_native_fixtures::run("heaven-blossom-journey")
}
