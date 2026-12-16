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
fn committed_party_loot_reaches_the_tracker_after_xp_retry() -> super::TestResult {
    run(Case::PartyLootRetry)
}

#[test]
fn committed_party_loot_with_inactive_peer_reaches_chat_without_tracker_credit() -> super::TestResult {
    run(Case::PartyLootInactive)
}

#[test]
fn committed_party_loot_does_not_hold_the_spell_lane_during_world_contention() -> super::TestResult {
    run(Case::PartyLootLock)
}


#[test]
fn committed_party_loot_rechecks_recipient_generation_after_the_roster_read() -> super::TestResult {
    run(Case::PartyLootReconnect)
}

#[test]
fn committed_party_loot_rechecks_shared_xp_mode_after_the_roster_read() -> super::TestResult {
    run(Case::PartyLootModeChanged)
}

#[test]
fn committed_party_loot_does_not_hold_runtime_while_waiting_for_attack_receipts() -> super::TestResult {
    run(Case::PartyLootReceiptWait)
}
