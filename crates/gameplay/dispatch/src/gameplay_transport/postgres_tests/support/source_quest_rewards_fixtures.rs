use super::{AdmittedSession, ComposedFreshAdmission, TestResult, fixture::Harness};
use crate::gameplay_transport::spell_premium_coordinator::{
    SpellPremiumCoordinator, purchase_fixture,
};
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;

pub(super) const OUTFOX_CLAIM: &str =
    "oteryn:reward-claim.quest.u8_1.to_outfox_afox_quest.mining_helmet";

pub(super) async fn accept_outfox_mission(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult {
    let [budrik] =
        super::classic_quests_fixtures::install(owner, admitted, ["oteryn:npc.budrik"]).await?;
    for (command, text) in [(9000, "hi"), (9001, "mission"), (9002, "yes")] {
        assert_eq!(
            super::qengine_rewards_fixtures::talk(owner, admitted, budrik, command, text).await?,
            NpcIntentDisposition::Ok,
            "{text}"
        );
    }
    Ok(())
}

pub(super) fn paradox_reward(claim: &str) -> bool {
    claim.starts_with("oteryn:reward-claim.quest.u7_24.the_paradox_tower.reward.")
}

pub(super) async fn seed_paradox_reward_progress(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    harness: &Harness,
) -> TestResult {
    // The full journey earns these values through the route and Riddler.
    // Stage only the pre-claim state here so this cohort isolates chest USE.
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "quest fence")?
        .ok_or("quest fence")?;
    let mut tx = harness.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    let seeded = sqlx::query(
        "INSERT INTO game_character_quest_tracks(
            character_id, track_key, quest_key, value, committed_character_revision
        )
        SELECT character_id, progress.track_key, 'oteryn:quest.the_paradox_tower_quest',
               progress.value, character_revision
        FROM game_character_roots
        CROSS JOIN (VALUES
            ('oteryn:quest-progress/first_paradox_access', 1),
            ('oteryn:quest-progress/l6/paradox/climb-complete', 1),
            ('oteryn:quest-progress/quest/u7_24/the_paradox_tower/mathemagics', 2),
            ('oteryn:quest-progress/quest/u7_24/the_paradox_tower/favorite_colour', 2)
        ) AS progress(track_key, value)
        WHERE character_id = encode($1,'hex')::uuid",
    )
    .bind(fence.character_id.as_bytes().as_slice())
    .execute(&mut *tx)
    .await?;
    assert_eq!(seeded.rows_affected(), 4);
    tx.commit().await?;
    Ok(())
}

/// A legacy once claim served by its exact World callback (legacy_world_claims.rs)
/// commits through the quest writer, which needs the admitted quest session.
pub(super) fn legacy_world_owned(claim: &str) -> TestResult<bool> {
    use oteryn_gameplay_quests::quest::world_callbacks::{legacy_world_claim, load};
    for callback in load()?.iter() {
        if legacy_world_claim(callback)?.is_some_and(|binding| binding.key == claim) {
            return Ok(true);
        }
    }
    Ok(false)
}

pub(super) fn premium_chest(claim: &str) -> bool {
    matches!(
        claim,
        "oteryn:reward-claim.kv.bananapremium"
            | "oteryn:reward-claim.kv.doublehero1"
            | "oteryn:reward-claim.kv.doublehero2"
            | "oteryn:reward-claim.kv.honeyflower"
            | "oteryn:reward-claim.kv.poisondaggers"
            | "oteryn:reward-claim.kv.shamantreasure"
            | "oteryn:reward-claim.kv.stealhring1"
            | "oteryn:reward-claim.kv.stealhring2"
            | "oteryn:reward-claim.kv.trollcave1"
            | "oteryn:reward-claim.kv.weddingring1"
            | "oteryn:reward-claim.kv.weddingring2"
            | "oteryn:reward-claim.quest.u7_2.parchment_room.bag"
            | "oteryn:reward-claim.quest.u7_5.elephant_tusk"
            | "oteryn:reward-claim.quest.u8_5.lone_medusa"
    )
}

pub(super) async fn reward_premium(
    h: &super::fixture::Harness,
    claim: &str,
) -> TestResult<Option<SpellPremiumCoordinator>> {
    if claim != "oteryn:reward-claim.quest.u8_2.the_thieves_guild_quest.reward_oasis"
        && claim != "oteryn:reward-claim.quest.u7_8.hunter_outfits.elane_crossbow"
        && claim != super::strong_potions_quest_journey_fixtures::CLAIM
        && claim != super::quest_container_chests_fixtures::FIREWALKER_CLAIM
        && !premium_chest(claim)
        && !paradox_reward(claim)
        && !claim.starts_with("oteryn:reward-claim.quest.u7_8.the_shattered_isles.")
        && !claim.starts_with("oteryn:reward-claim.quest.u8_54.the_new_frontier.")
    {
        return Ok(None);
    }
    let (consumer, clock, activation, _) = purchase_fixture::current(super::fixture::id(40));
    h.root
        .latch_premium_activation(
            &activation.activation_id,
            activation.switch_over_us,
            activation.switch_over_us + 60_000_000,
        )
        .await
        .map_err(super::fixture::debug)?;
    Ok(Some(SpellPremiumCoordinator::new(
        consumer,
        Some(clock),
        Some(activation),
        Some(h.root.clone()),
    )))
}

pub(super) async fn admit_reward_character(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    claim: &str,
) -> TestResult {
    if owner.premium_coordinator.is_some() {
        owner.admit_premium(super::fixture::id(40), admitted.game_session_id);
    }
    if claim.starts_with("oteryn:reward-claim.quest.u7_8.the_shattered_isles.") {
        super::questpc8_magic_sword_fixtures::raise_level(owner, admitted, 20, 203).await?;
    }
    Ok(())
}

pub(super) fn free_account(harness: &Harness) -> SpellPremiumCoordinator {
    let (_, clock, activation, mut evidence) = purchase_fixture::current(super::fixture::id(40));
    evidence.state = crate::durability::premium_fence::EntitlementState::None;
    evidence.entitlement_id = None;
    let consumer = std::sync::Arc::new(crate::premium::PremiumConsumer::default());
    consumer.prove_for_test(evidence);
    SpellPremiumCoordinator::new(
        consumer,
        Some(clock),
        Some(activation),
        Some(harness.root.clone()),
    )
}

pub(super) async fn premium_claim_snapshot(harness: &Harness) -> TestResult<serde_json::Value> {
    Ok(sqlx::query_scalar(
        "SELECT jsonb_build_object(
            'items', (SELECT jsonb_agg(to_jsonb(i) ORDER BY item_instance_id) FROM game_item_instances i),
            'quests', (SELECT jsonb_agg(to_jsonb(q) ORDER BY quest_key) FROM game_character_quest_states q),
            'tracks', (SELECT jsonb_agg(to_jsonb(t) ORDER BY track_key) FROM game_character_quest_tracks t),
            'claims', (SELECT count(*) FROM game_reward_claims),
            'reservations', (SELECT count(*) FROM game_reward_claim_mint_reservations),
            'receipts', (SELECT count(*) FROM game_reward_claim_mint_receipts),
            'audit', (SELECT count(*) FROM game_item_audit_outbox))",
    ).fetch_one(&harness.pool).await?)
}
