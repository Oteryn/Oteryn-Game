use super::fixture::{Harness, debug};
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use crate::durability::character_authority::ReconciledCharacterAuthority;
use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::quest_state::{QuestCause, QuestTransitionOutcome, QuestTransitionRequest};
use crate::durability::reward_claim_mint::{
    QuestRewardAdmission, RewardClaimMintContent, RewardClaimMintRequest,
};
use crate::foundation::{CommandId, CommandRef};
use crate::gameplay_transport::item_ref_admission::{NativeItemWeights, generation_item_facts};
use oteryn_gameplay_quests::quest::{
    QuestComparison, QuestEffect, QuestEffectKind, QuestTransition, reward_callbacks,
};
use std::sync::Arc;

pub(super) const SCENARIO: &str = "q115-firewater";

pub(super) async fn exercise(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    h: &Harness,
    authority: &ReconciledCharacterAuthority<'_, '_>,
) -> TestResult {
    let session = admitted.game_session_id;
    let command = |number| -> TestResult<_> {
        Ok(CommandRef::new(
            session,
            CommandId::new(number).map_err(debug)?,
        ))
    };
    let catalogue = owner.quest_catalogue.as_ref().ok_or("quest catalogue")?;
    let callback = reward_callbacks::offered_for(catalogue)?
        .into_iter()
        .find(|row| row.key == "oteryn:quest-reward/unnatural-selection/firewater-return")
        .ok_or("Firewater Burn hand-in")?;
    let [pot] = callback.take.as_slice() else {
        return Err("authored Firewater Burn debit".into());
    };
    let beer = pot.fluid_subtype.ok_or("typed beer input")?;
    let crest = &callback.give.as_ref().ok_or("authored reward")?.item;
    let seed_key = "oteryn:quest-transition/fixture/firewater-resume";
    let catalogue = Arc::new(
        catalogue
            .with_fixture_transition(QuestTransition {
                key: seed_key.into(),
                quest: callback.quest.clone(),
                effects: callback
                    .storage
                    .iter()
                    .map(|state| QuestEffect {
                        track: state.track.clone(),
                        from: QuestComparison::Any,
                        effect: QuestEffectKind::Set(state.minimum),
                    })
                    .collect(),
                completes: false,
                experience: None,
                world_change: None,
            })
            .map_err(debug)?,
    );
    let current = || async {
        owner
            .current_quest_fence(session)
            .await
            .map_err(|()| "quest fence")?
            .ok_or("quest fence")
    };
    let fence = current().await?;
    let mut slot = owner.revision_sequencer.acquire(fence.character_id).await;
    let seeded = slot
        .commit_quest_transition(
            owner.root,
            authority,
            owner.holder,
            fence,
            QuestTransitionRequest {
                transition_key: seed_key.into(),
                cause: QuestCause::Command(command(8100)?),
            },
            Arc::clone(&catalogue),
        )
        .await
        .map_err(debug)?;
    assert!(matches!(seeded, QuestTransitionOutcome::Committed(_)));
    drop(slot);

    let native = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .ok_or("native items")?;
    let weights = NativeItemWeights(native).with_wheel(owner.premium_coordinator);
    let facts = |production_key: &str| {
        generation_item_facts(
            native,
            &TypedDefinitionRef {
                family: "Item".into(),
                production_key: production_key.into(),
                revision_ref: "definition-r1".into(),
            },
        )
        .map_err(debug)
    };
    let mint_pots = async |number, subtype, count| {
        let fence = current().await?.item_fence();
        let request = RewardClaimMintRequest {
            cooldown_hours: None,
            backpack_outputs: false,
            root_charges_remaining: None,
            root_fluid_subtype: None,
            additional_items: Vec::new(),
            command: command(number)?,
            claim: TypedDefinitionRef {
                family: "RewardClaim".into(),
                production_key: format!("fixture:reward.firewater-{number}"),
                revision_ref: "definition-r1".into(),
            },
            source_placement: format!("fixture:placement.firewater-{number}"),
            item: facts("oteryn:item.tibia.i2853")?,
            quantity: 1,
            contents: (0..count)
                .map(|_| {
                    Ok(RewardClaimMintContent {
                        charges_remaining: None,
                        item: facts(&pot.item)?,
                        quantity: 1,
                        fluid_subtype: subtype,
                        key_number: None,
                        text: None,
                    })
                })
                .collect::<TestResult<Vec<_>>>()?,
            backpack: facts("oteryn:item.tibia.i2854")?,
            content_revision: format!(
                "sha256:{}",
                native
                    .source_digest()
                    .iter()
                    .map(|byte| format!("{byte:02x}"))
                    .collect::<String>()
            ),
            ruleset_revision: "ruleset-1".into(),
            sim_revision: "sim-1".into(),
            root_text: None,
            achievement: None,
            quest_transition: None,
            key_number: None,
        };
        let mut frozen = h
            .root
            .freeze_reward_claim_mint_weighted(authority, &h.node, fence, request, &weights)
            .await
            .map_err(debug)?;
        h.root
            .commit_reward_claim_mint_weighted_noticed(
                authority,
                &h.node,
                fence,
                &mut frozen,
                None,
                &weights,
            )
            .await
            .map_err(debug)?;
        TestResult::Ok(())
    };
    let exchange = async |number| {
        let fence = current().await?;
        let mut slot = owner.revision_sequencer.acquire(fence.character_id).await;
        let outcome = slot
            .commit_quest_reward(
                owner.root,
                authority,
                owner.holder,
                fence,
                QuestTransitionRequest {
                    transition_key: callback.key.clone(),
                    cause: QuestCause::Command(command(number)?),
                },
                Arc::clone(&catalogue),
                QuestRewardAdmission {
                    selected_fish: None,
                    native,
                    weights: &weights,
                    fee_payment: None,
                    actor_conditions: None,
                    carried_use: None,
                    creature_use: None,
                    peer_use: None,
                },
                &owner.premium_coordinator,
            )
            .await
            .map_err(debug)?;
        TestResult::Ok(outcome)
    };
    let wrong_fluid = if beer == 1 { 2 } else { 1 };
    mint_pots(8200, None, 1).await?;
    mint_pots(8201, Some(wrong_fluid), 1).await?;
    let pots = || async {
        sqlx::query_as::<_, (Option<i16>,)>(
            "SELECT fluid_subtype FROM game_item_instances LEFT JOIN game_item_fluid_states USING (item_instance_id)
             WHERE definition_production_key=$1 AND lifecycle=1 ORDER BY fluid_subtype NULLS FIRST",
        ).bind(&pot.item).fetch_all(&h.pool).await
    };
    let evidence = || async {
        sqlx::query_as::<_, (i64, i64, i64, i64)>(
            "SELECT (SELECT count(*) FROM game_item_instances WHERE definition_production_key=$1 AND lifecycle=1),
                    (SELECT count(*) FROM game_character_quest_states WHERE quest_key=$2 AND completed_character_revision IS NOT NULL),
                    (SELECT count(*) FROM game_quest_callback_consumptions WHERE transition_key=$3),
                    (SELECT count(*) FROM game_quest_reward_sources WHERE transition_key=$3)",
        ).bind(crest).bind(&callback.quest).bind(&callback.key).fetch_one(&h.pool).await
    };
    assert!(matches!(
        exchange(8300).await?,
        QuestTransitionOutcome::Refused(_)
    ));
    let stages = || async {
        let mut values = Vec::new();
        for state in &callback.storage {
            values.push(super::m39_bone_journey_fixtures::stage(h, &state.track).await?);
        }
        TestResult::Ok(values)
    };
    assert_eq!(
        stages().await?,
        callback
            .storage
            .iter()
            .map(|state| Some(state.minimum))
            .collect::<Vec<_>>()
    );
    assert_eq!(
        pots().await?,
        vec![(None,), (Some(i16::from(wrong_fluid)),)]
    );
    assert_eq!(evidence().await?, (0, 0, 0, 0));
    mint_pots(8202, Some(beer), 2).await?;
    assert!(matches!(
        exchange(8301).await?,
        QuestTransitionOutcome::Committed(_)
    ));
    assert_eq!(
        pots().await?,
        vec![
            (None,),
            (Some(i16::from(wrong_fluid)),),
            (Some(i16::from(beer)),)
        ]
    );
    assert_eq!(
        stages().await?,
        callback
            .storage
            .iter()
            .map(|state| Some(state.set))
            .collect::<Vec<_>>()
    );
    assert_eq!(evidence().await?, (1, 1, 1, 1));
    assert!(matches!(
        exchange(8301).await?,
        QuestTransitionOutcome::AlreadyCommitted(_)
    ));
    assert_eq!(evidence().await?, (1, 1, 1, 1));
    Ok(())
}
