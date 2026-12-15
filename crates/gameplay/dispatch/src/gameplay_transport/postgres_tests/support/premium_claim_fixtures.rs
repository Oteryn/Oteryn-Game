use super::{
    TestResult,
    fixture::{Harness, id},
};
use crate::durability::premium_fence::EntitlementState;
use crate::gameplay_transport::spell_premium_coordinator::{
    SpellPremiumCoordinator, purchase_fixture,
};
use crate::premium::PremiumConsumer;
use std::sync::Arc;

pub(super) fn free_account(harness: &Harness) -> SpellPremiumCoordinator {
    let (_, clock, activation, mut evidence) = purchase_fixture::current(id(40));
    evidence.state = EntitlementState::None;
    evidence.entitlement_id = None;
    let consumer = Arc::new(PremiumConsumer::default());
    consumer.prove_for_test(evidence);
    SpellPremiumCoordinator::new(
        consumer,
        Some(clock),
        Some(activation),
        Some(harness.root.clone()),
    )
}

pub(super) async fn snapshot(harness: &Harness) -> TestResult<serde_json::Value> {
    Ok(sqlx::query_scalar(
        "SELECT jsonb_build_object(
            'items', (SELECT jsonb_agg(to_jsonb(i) ORDER BY item_instance_id) FROM game_item_instances i),
            'quests', (SELECT jsonb_agg(to_jsonb(q) ORDER BY quest_key) FROM game_character_quest_states q),
            'claims', (SELECT count(*) FROM game_reward_claims),
            'reservations', (SELECT count(*) FROM game_reward_claim_mint_reservations),
            'receipts', (SELECT count(*) FROM game_reward_claim_mint_receipts),
            'audit', (SELECT count(*) FROM game_item_audit_outbox))",
    ).fetch_one(&harness.pool).await?)
}
