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
    with_expiry(root, account, peers).0
}

#[allow(dead_code, reason = "Team Finder cases are mounted only in their PostgreSQL shards")]
pub(super) fn with_expiry(
    root: &DurabilityRoot,
    account: [u8; 16],
    peers: &[[u8; 16]],
) -> (SpellPremiumCoordinator, impl Fn([u8; 16]) + use<>) {
    let (consumer, clock, activation, evidence) = purchase_fixture::current(account);
    for &peer in peers {
        let mut proof = evidence.clone();
        proof.account_id = peer;
        consumer.prove_for_test(proof);
    }
    let coordinator = SpellPremiumCoordinator::new(
        consumer.clone(), Some(clock), Some(activation), Some(root.clone()),
    );
    (coordinator, move |account| {
        let mut expired = evidence.clone();
        expired.account_id = account;
        expired.state = crate::durability::premium_fence::EntitlementState::Expired;
        expired.effective_until_us = expired.authority_issued_at_us;
        expired.lifecycle_revision += 1;
        expired.authority_revision += 1;
        consumer.prove_for_test(expired);
    })
}
