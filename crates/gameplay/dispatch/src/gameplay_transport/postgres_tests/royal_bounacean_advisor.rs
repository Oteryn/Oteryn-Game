//! Exercise the fenced NPC grant transaction at both outfit journal boundaries.
use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::quest_state::{
    QuestCause, QuestTransitionOutcome, QuestTransitionRequest, npc_program::NpcProgramRequest,
};
use crate::foundation::{CommandId, CommandRef};
use oteryn_gameplay_quests::quest::{
    QuestComparison, QuestEffect, QuestEffectKind, QuestTransition, loader,
    npc_rules::NpcRuleTrigger, source_deaths,
};
use std::sync::Arc;

#[test]
fn royal_bounacean_base_grant_is_once_and_john_requires_preservation() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("q115-royal-advisor", || {
        run(async |admin| {
            let h = Harness::create_appearance(admin, "q115_royal_advisor").await?;
            let result = exercise(&h).await;
            let cleanup = h.cleanup().await;
            result?;
            cleanup?;
            Ok(())
        })
    })
}

async fn exercise(h: &Harness) -> TestResult {
    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
    let deps = Dependencies::new()?;
    let owner = deps.owner(h, &authority);
    let (controller, activation) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            deps.admitted.world_id, "content-1",
        )?;
    let generation = controller.active().ok_or("active content")?;
    let native = generation.native_gameplay().ok_or("native content")?;
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice())
        .bind(generation.identity().server_artifact_digest().as_slice())
        .bind(generation.identity().client_artifact_digest().as_slice())
        .bind(activation.frame_binding().digest().as_slice()).execute(&h.pool).await?;

    let victory = source_deaths::rule("oteryn:quest-transition/royal-bounacean-advisor/first-victory")
        .ok_or("Yselda victory rule")?;
    let effect = victory.effects.first().ok_or("Yselda victory track")?;
    let seed = "oteryn:quest-transition/royal-bounacean-advisor/fixture-first-win";
    let catalogue = Arc::new(loader::load_embedded_quest_state("content-1").map_err(debug)?
        .catalogue().with_fixture_transition(QuestTransition {
            key: seed.into(), quest: victory.quest.clone(),
            effects: vec![QuestEffect {
                track: effect.track.clone(), from: QuestComparison::Eq(effect.default),
                effect: QuestEffectKind::Set(effect.set.ok_or("Yselda victory value")?),
            }],
            completes: false, experience: None, world_change: None,
        }).map_err(debug)?);
    let fence = owner.current_quest_fence(deps.admitted.game_session_id).await
        .map_err(debug)?.ok_or("current quest fence")?;
    let permit = owner.optional_spell_lane_permit().await.ok_or("NPC lane")?;
    let command = |ordinal| -> TestResult<_> {
        Ok(CommandRef::new(fence.game_session_id, CommandId::new(ordinal).map_err(debug)?))
    };
    let mut slot = owner.revision_sequencer.acquire(fence.character_id).await;
    let seeded = slot.commit_quest_transition(
        owner.root, owner.character, owner.holder, fence,
        QuestTransitionRequest {
            transition_key: seed.into(), cause: QuestCause::Command(command(7100)?),
        }, Arc::clone(&catalogue),
    ).await.map_err(debug)?;
    assert!(matches!(seeded, QuestTransitionOutcome::Committed(_)));

    for (ordinal, npc, branch, expected) in [
        (7101, "kesar_the_younger_day", "base", true),
        (7102, "kesar_the_younger_day", "base", false),
        (7103, "john_bounac", "first-addon", false),
    ] {
        let result = slot.commit_npc_program(
            owner.root, owner.character, owner.holder, &permit, fence,
            NpcProgramRequest {
                command: command(ordinal)?,
                npc: format!("oteryn:npc.{npc}"),
                trigger: NpcRuleTrigger::Say,
                message: "yselda".into(), topic: 0,
                transition_key: format!("oteryn:quest-npc/royal-bounacean-advisor/{npc}/{branch}"),
            }, Arc::clone(&catalogue),
            &crate::gameplay_transport::item_ref_admission::NativeItemWeights(native)
                .with_wheel(owner.premium_coordinator),
            &owner.premium_coordinator,
        ).await.map_err(debug)?;
        assert_eq!(matches!(result.transition, QuestTransitionOutcome::Committed(_)), expected, "{result:?}");
    }
    let grants: Vec<String> = sqlx::query_scalar(
        "SELECT unlock_key FROM game_account_appearance_unlocks
         WHERE unlock_key LIKE 'oteryn:outfit.royal_bounacean_advisor/quest-grant/%'
         ORDER BY unlock_key LIMIT 7",
    ).fetch_all(&h.pool).await?;
    // Equal female and male rewards share one sex-neutral grant.
    assert_eq!(grants, ["oteryn:outfit.royal_bounacean_advisor/quest-grant/0"]);
    Ok(())
}
