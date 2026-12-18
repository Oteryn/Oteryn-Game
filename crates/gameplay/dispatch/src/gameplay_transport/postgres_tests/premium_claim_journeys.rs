//! Each selected source runs the free-account refusal, Premium USE, fresh
//! second USE and durable replay checks in the catalogue dispatch fixture.
use super::{TestResult, quest_catalogue_chests_fixtures as chests};

fn journey(sources: &[(&str, u16)]) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let mut cases =
        chests::cases_including(|claim| sources.iter().any(|source| source.0 == claim))?;
    cases.retain(|case| sources.contains(&(case.claim.as_str(), case.unique)));
    assert_eq!(cases.len(), sources.len());
    for case in &cases {
        assert!(case.servable && super::source_quest_rewards_fixtures::premium_chest(&case.claim));
    }
    chests::execute(cases)
}

#[test]
fn stealth_ring_premium_claim() -> TestResult {
    journey(&[
        ("oteryn:reward-claim.kv.stealhring1", 6174),
        ("oteryn:reward-claim.kv.stealhring2", 6175),
    ])
}

#[test]
fn studded_legs_premium_claim() -> TestResult {
    journey(&[("oteryn:reward-claim.kv.honeyflower", 6182)])
}

#[test]
fn studded_shield_premium_claim() -> TestResult {
    journey(&[("oteryn:reward-claim.kv.bananapremium", 6017)])
}

#[test]
fn troll_cave_premium_claim() -> TestResult {
    journey(&[("oteryn:reward-claim.kv.trollcave1", 6039)])
}

#[test]
fn wedding_ring_premium_claim() -> TestResult {
    journey(&[
        ("oteryn:reward-claim.kv.weddingring1", 6043),
        ("oteryn:reward-claim.kv.weddingring2", 6044),
    ])
}
