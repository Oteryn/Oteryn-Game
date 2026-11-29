use crate::durability::DurabilityRoot;
use crate::gameplay_transport::spell_premium_coordinator::{
    SpellPremiumCoordinator, purchase_fixture,
};

#[allow(
    dead_code,
    reason = "Team Finder cases are mounted only in their PostgreSQL shards"
)]
pub(super) fn coordinator(
    root: &DurabilityRoot,
    account: [u8; 16],
    peers: &[[u8; 16]],
) -> SpellPremiumCoordinator {
    let (consumer, clock, activation, mut evidence) = purchase_fixture::current(account);
    for &peer in peers {
        evidence.account_id = peer;
        consumer.prove_for_test(evidence.clone());
    }
    SpellPremiumCoordinator::new(consumer, Some(clock), Some(activation), Some(root.clone()))
}
