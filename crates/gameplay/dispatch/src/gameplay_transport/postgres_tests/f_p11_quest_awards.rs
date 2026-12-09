//! Sleeping Dragon refusals and atomic Wayfarer completion through the NPC owner.

use super::classic_quests_fixtures::{install, progress, talk};
use super::fixture::{Harness, debug};
use super::kill_reward_e2e_fixtures::scenario_thread;
use super::{
    AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult, prepare_current_session,
};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::durability::quest_state::{QuestCause, QuestTransitionOutcome, QuestTransitionRequest};
use crate::foundation::{CommandId, CommandRef};
use crate::gameplay_transport::connection::{
    FirstEntryOutcome, FreshAdmissionAuthority, UseCommand,
};
use oteryn_gameplay_quests::quest::{
    QuestComparison, QuestEffect, QuestEffectKind, QuestTransition, loader,
    wrath_sleeping_dragon as quest,
};
use oteryn_protocol_oteryn::npc_service::{NpcIntentDisposition, NpcTalkIntent};
use std::sync::Arc;
use std::time::Duration;

#[test]
fn f_p11_sleeping_dragon_refuses_ineligible_dreams_and_rolls_back_failed_wayfarer_insert()
-> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run_async(async |admin| {
        super::reset();
        let h = Harness::create_with_admission_seed(admin, "p11_wayfarer_refusals", true, false)
            .await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let deps = Dependencies::new()?;
        let mut owner = deps.owner(&h, &authority);
        deps.initialize(&owner).await;
        owner
            .runtime
            .lock()
            .await
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        let mut admitted = deps.admitted;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        let (current, _) = FreshAdmissionStore::from_root(h.root.clone())
            .current_session_at(admitted.game_session_id)
            .await?;
        admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
        let lowered = loader::load_embedded_quest_state("content-1").map_err(debug)?;
        owner.quest_catalogue = Some(Arc::new(lowered.catalogue().clone()));
        owner.admit_quest_session(&admitted).await;
        let [dragon] = install(&owner, &admitted, [quest::NPC]).await?;
        let dialogue: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../../../content/dialogues/quests-2/wrath-sleeping-dragon.json"
        ))?;
        let opening = dialogue["entry_keyword"].as_str().ok_or("opening word")?;

        // Crystal 201189f8 data-global/npc/a_sleeping_dragon.lua:67-85
        // requires both Questline 27 and the interdimensional potion.
        for (command, questline, potion) in [(100, 26, 1), (110, 27, 0)] {
            set_prerequisites(&mut owner, &admitted, command, questline, potion).await?;
            assert_eq!(
                talk(&mut owner, &admitted, dragon, command + 1, "hi")
                    .await?
                    .len(),
                1
            );
            assert!(
                talk(&mut owner, &admitted, dragon, command + 2, opening)
                    .await?
                    .is_empty()
            );
            assert!(
                talk(&mut owner, &admitted, dragon, command + 3, "use mirror")
                    .await?
                    .is_empty()
            );
            assert_eq!(counts(&h).await?, (0, 0, 0));
            assert_eq!(
                progress(&owner, &admitted, &authority, quest::QUESTLINE).await?,
                questline
            );
            assert_eq!(
                progress(&owner, &admitted, &authority, quest::MISSION).await?,
                1
            );
            assert_eq!(
                progress(&owner, &admitted, &authority, quest::POTION).await?,
                potion
            );
        }

        set_prerequisites(&mut owner, &admitted, 120, 27, 1).await?;
        assert_eq!(
            talk(&mut owner, &admitted, dragon, 121, "hi").await?.len(),
            1
        );
        let entry = talk(&mut owner, &admitted, dragon, 122, opening).await?;
        assert_eq!(serde_json::to_value(entry)?, dialogue["entry_messages"]);
        let steps = dialogue["steps"].as_array().ok_or("dream steps")?;
        let (last, preceding) = steps.split_last().ok_or("dream finale")?;
        for (index, step) in preceding.iter().enumerate() {
            let lines = talk(
                &mut owner,
                &admitted,
                dragon,
                130 + u64::try_from(index)?,
                step["keyword"].as_str().ok_or("dream word")?,
            )
            .await?;
            assert_eq!(serde_json::to_value(lines)?, step["messages"]);
        }
        let finale = last["keyword"].as_str().ok_or("final dream word")?;
        sqlx::raw_sql(
            "CREATE FUNCTION p11_reject_award() RETURNS trigger LANGUAGE plpgsql AS
             $$ BEGIN RAISE EXCEPTION 'P11 award rollback probe'; END $$;
             CREATE TRIGGER p11_reject_award BEFORE INSERT ON game_account_achievements
             FOR EACH ROW EXECUTE FUNCTION p11_reject_award()",
        )
        .execute(&h.pool)
        .await?;
        let command = UseCommand {
            game_session_id: admitted.game_session_id,
            command_id: 170,
            item_fence: admitted.item_fence,
        };
        owner.clock_origin = owner
            .clock_origin
            .checked_sub(Duration::from_secs(2))
            .ok_or("NPC clock")?;
        let failed = owner
            .npc_talk(
                deps.actor,
                command,
                NpcTalkIntent {
                    npc_actor: dragon,
                    text: finale.into(),
                },
            )
            .await;
        assert_eq!(failed.disposition, NpcIntentDisposition::Rejected);
        assert!(failed.conversation.is_none());
        assert_eq!(counts(&h).await?, (0, 0, 0));
        assert_eq!(
            progress(&owner, &admitted, &authority, quest::QUESTLINE).await?,
            27
        );
        assert_eq!(
            progress(&owner, &admitted, &authority, quest::MISSION).await?,
            1
        );
        assert_eq!(
            progress(&owner, &admitted, &authority, quest::POTION).await?,
            1
        );
        sqlx::raw_sql(
            "DROP TRIGGER p11_reject_award ON game_account_achievements;
             DROP FUNCTION p11_reject_award()",
        )
        .execute(&h.pool)
        .await?;
        if failed.unknown {
            let result = owner
                .resume_npc_bank(deps.actor, command)
                .await
                .ok_or("rollback reconciliation")?;
            assert!(!result.unknown);
            assert_eq!(result.disposition, NpcIntentDisposition::Rejected);
            assert!(result.conversation.is_none());
        }
        let lines = talk(&mut owner, &admitted, dragon, 171, finale).await?;
        assert_eq!(serde_json::to_value(lines)?, last["messages"]);
        assert_eq!(counts(&h).await?, (1, 1, 1));
        assert_eq!(
            progress(&owner, &admitted, &authority, quest::QUESTLINE).await?,
            28
        );
        assert_eq!(
            progress(&owner, &admitted, &authority, quest::MISSION).await?,
            2
        );
        let award = owner
            .observe_achievement_notice_facts(admitted)
            .await
            .ok_or("Wayfarer observation")?;
        assert_eq!(
            (award.watermark.fact_count, award.watermark.total_points),
            (1, 3)
        );
        let facts = award.facts.ok_or("complete achievement facts")?;
        assert_eq!(facts.len(), 1);
        assert_eq!(facts[0].key, "oteryn:achievement/wayfarer");
        for id in [171, 172] {
            talk(&mut owner, &admitted, dragon, id, finale).await?;
            assert_eq!(counts(&h).await?, (1, 1, 1));
        }
        drop(authority);
        drop(seal);
        h.cleanup().await?;
        eprintln!(
            "POSTGRES_CASE_COMPLETED f_p11_sleeping_dragon_refuses_ineligible_dreams_and_rolls_back_failed_wayfarer_insert"
        );
        Ok(())
    })
}

async fn set_prerequisites(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    command: u64,
    questline: i64,
    potion: i64,
) -> TestResult {
    let key = format!("oteryn:quest-transition/p11-dream-fixture-{command}");
    let catalogue = Arc::new(
        owner
            .quest_catalogue
            .as_ref()
            .ok_or("quest catalogue")?
            .with_fixture_transition(QuestTransition {
                key: key.clone(),
                quest: quest::QUEST.into(),
                effects: [
                    (quest::QUESTLINE, questline),
                    (quest::MISSION, 1),
                    (quest::POTION, potion),
                ]
                .into_iter()
                .map(|(track, value)| QuestEffect {
                    track: track.into(),
                    from: QuestComparison::Any,
                    effect: QuestEffectKind::Set(value),
                })
                .collect(),
                completes: false,
                experience: None,
                world_change: None,
            })
            .map_err(debug)?,
    );
    owner.quest_catalogue = Some(catalogue.clone());
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "quest fence lookup")?
        .ok_or("quest fence")?;
    let result = owner
        .revision_sequencer
        .acquire(fence.character_id)
        .await
        .commit_quest_transition(
            owner.root,
            owner.character,
            owner.holder,
            fence,
            QuestTransitionRequest {
                transition_key: key,
                cause: QuestCause::Command(CommandRef::new(
                    admitted.game_session_id,
                    CommandId::new(command).map_err(debug)?,
                )),
                catalogue,
            },
        )
        .await
        .map_err(debug)?;
    assert!(matches!(result, QuestTransitionOutcome::Committed(_)));
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;
    Ok(())
}

async fn counts(h: &Harness) -> TestResult<(i64, i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT (SELECT count(*) FROM game_account_achievements WHERE achievement_key = 'oteryn:achievement/wayfarer'),
                (SELECT count(*) FROM game_account_achievement_grant_requests WHERE achievement_key = 'oteryn:achievement/wayfarer'),
                (SELECT count(*) FROM game_character_quest_receipts WHERE transition_key = $1)"
    ).bind(quest::COMPLETE).fetch_one(&h.pool).await?)
}
