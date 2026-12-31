use super::engitem_reward_text::{Weights, definition, equip_backpack};
use crate::bestiary_postgres_harness::{
    Harness, TestResult, configured_admin, debug, item_fence, runtime,
};
use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::reward_claim_mint::{RewardClaimMintOutcome, RewardClaimMintRequest};
use crate::foundation::{CommandId, CommandRef};
use oteryn_gameplay_content::content::native_gameplay::test_support::activated_with_loot_tables;
use oteryn_gameplay_items::item_ref_admission::generation_item_facts;

#[test]
fn unacknowledged_reward_reservation_releases_claim_for_next_command() -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new().stack_size(64 << 20).spawn(move || -> Result<(), String> {
        runtime().map_err(debug)?.block_on(async move {
            let h = Harness::create(admin, "reward_reservation_retirement", true).await?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
            let fence = item_fence()?;
            let (controller, _) = activated_with_loot_tables(fence.runtime_scope.world_id(), None);
            let native = controller.active().and_then(|g| g.native_gameplay()).ok_or("native items")?;
            let weights = Weights(native);
            equip_backpack(&h, &authority, native, &weights).await?;
            let command = CommandRef::new(fence.game_session_id, CommandId::new(100).map_err(debug)?);
            let request = RewardClaimMintRequest {
                command,
                claim: TypedDefinitionRef {
                    family: "RewardClaim".into(),
                    production_key: "oteryn:reward-claim.kv.circleroom1".into(),
                    revision_ref: "reward-claim-r1".into(),
                },
                source_placement: "oteryn:placement/reward-claim.kv.circleroom1/0".into(),
                cooldown_hours: None,
                backpack_outputs: false,
                root_charges_remaining: None,
                root_fluid_subtype: None,
                item: generation_item_facts(native, &definition(3279)).map_err(debug)?,
                quantity: 1,
                contents: Vec::new(),
                additional_items: Vec::new(),
                root_text: None,
                backpack: generation_item_facts(native, &definition(2854)).map_err(debug)?,
                content_revision: format!("sha256:{}", native.source_digest().iter()
                    .map(|b| format!("{b:02x}")).collect::<String>()),
                ruleset_revision: "ruleset-1".into(),
                sim_revision: "sim-1".into(),
                achievement: None,
                quest_transition: Some("oteryn:quest-transition/kv/circleroom1/chest".into()),
                key_number: None,
            };
            let (result, lost) = crate::durability::with_single_stalled_commit_response(
                0, h.root.freeze_reward_claim_mint_weighted(
                    &authority, &h.node, fence, request.clone(), &weights,
                ),
            ).await;
            assert!(lost && result.is_err(), "reservation must reach COMMIT and lose its answer");
            assert!(!h.root.settle_reward_use_receipt(&authority, fence, command).await?);
            assert!(!h.root.settle_reward_use_receipt(&authority, fence, command).await?);
            let mut next = request;
            next.command = CommandRef::new(fence.game_session_id, CommandId::new(101).map_err(debug)?);
            let mut candidate = h.root.freeze_reward_claim_mint_weighted(
                &authority, &h.node, fence, next, &weights,
            ).await?;
            let (outcome, _) = h.root.commit_reward_claim_mint_weighted_noticed(
                &authority, &h.node, fence, &mut candidate, None, &weights,
            ).await?;
            assert!(matches!(outcome, RewardClaimMintOutcome::Committed(_)));
            eprintln!("PG_EXECUTED unacknowledged_reward_reservation_releases_claim_for_next_command");
            drop(authority);
            drop(seal);
            h.cleanup().await
        }).map_err(|error: Box<dyn std::error::Error>| error.to_string())
    })?.join().map_err(|_| "reward reservation test panicked")?.map_err(Into::into)
}
