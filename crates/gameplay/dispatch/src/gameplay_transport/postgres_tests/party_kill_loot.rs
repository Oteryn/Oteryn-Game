use super::party_xp_fixtures::{Case, run};

#[test]
fn committed_party_loot_preserves_peer_personal_totals_and_posts_a_notice() -> super::TestResult {
    run(Case::PartyLoot)
}

#[test]
fn committed_party_loot_with_shared_xp_reaches_the_tracker() -> super::TestResult {
    run(Case::PartyLootShared)
}

#[test]
fn committed_party_loot_does_not_hold_the_spell_lane_during_world_contention() -> super::TestResult {
    run(Case::PartyLootLock)
}
