//! Exercise Charos's fenced durable NPC transaction with persisted discovery fixtures.
use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::quest_state::{
    QuestTransitionOutcome, grizzly::GrizzlyPremiumGate, npc_program::NpcProgramRequest,
};
use crate::foundation::{CommandId, CommandRef};
use crate::gameplay_transport::item_ref_admission::NativeItemWeights;
use oteryn_gameplay_quests::quest::{
    loader,
    npc_rules::{NpcRuleCatalog, NpcRuleGuard, NpcRuleTrigger},
};
use std::sync::Arc;

const QUEST: &str = "oteryn:quest.authored.measuring_tibia_quest";

struct Premium;
impl GrizzlyPremiumGate for Premium {
    async fn task_permitted(
        &self,
        _tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        _account: [u8; 16],
    ) -> Result<bool, crate::durability::DurabilityError> {
        Ok(true)
    }
}

#[test]
fn charos_requires_persisted_complete_areas_and_settles_each_reward_once() -> TestResult {
    charos_survey_journey(false)
}

#[test]
fn charos_count_dialogue_settles_each_reward_once() -> TestResult {
    charos_survey_journey(true)
}

fn charos_survey_journey(count_dialogue: bool) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("measuring-tibia", move || {
        run(async move |admin| {
            let tag = if count_dialogue {
                "measuring_tibia_count"
            } else {
                "measuring_tibia"
            };
            let h = Harness::create_with_admission_seed(admin, tag, true, false).await?;
            prepare_current_session(&h).await?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let deps = Dependencies::new()?;
            let owner = deps.owner(&h, &authority);
            let (controller, _) =
                super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                    deps.admitted.world_id,
                    "content-1",
                )?;
            let native = controller
                .active()
                .and_then(|g| g.native_gameplay())
                .ok_or("native content")?;
            let catalogue = Arc::new(
                loader::load_embedded_quest_state("content-1")
                    .map_err(debug)?
                    .catalogue()
                    .clone(),
            );
            let source = NpcRuleCatalog::runtime().map_err(debug)?;
            let program = source.program(QUEST).ok_or("Charos source programme")?;
            let area_ids = program
                .document
                .rules
                .iter()
                .flat_map(|rule| &rule.guards)
                .find_map(|guard| match guard {
                    NpcRuleGuard::CyclopediaAreas { areas, minimum } if *minimum == areas.len() => {
                        Some(areas)
                    }
                    _ => None,
                })
                .ok_or("final region list")?;
            let pairs: Vec<_> = area_ids.iter().map(|area| (*area, *area + 400)).collect();
            let membership: Vec<_> = pairs
                .iter()
                .flat_map(|(area, child)| [(*area, *child), (*area, *child + 100)])
                .collect();
            let items = NativeItemWeights(native)
                .with_wheel(None)
                .with_cyclopedia(Some(membership.clone()));
            let fence = owner
                .current_quest_fence(deps.admitted.game_session_id)
                .await
                .map_err(|()| "quest fence")?
                .ok_or("active session")?;
            let permit = owner.optional_spell_lane_permit().await.ok_or("NPC lane")?;
            let request = |number, branch: &str| -> TestResult<_> {
                let (message, topic, branch) = match (count_dialogue, branch) {
                    (true, "enrol") => ("yes", 2, "enrol-dialogue"),
                    (true, "report-10") => ("ten", 3, "ten-report"),
                    (true, "report-15") => ("fifteen", 3, "fifteen-report"),
                    (true, "report-20") => ("twenty", 3, "twenty-report"),
                    _ => ("report", 0, branch),
                };
                Ok(NpcProgramRequest {
                    command: CommandRef::new(
                        fence.game_session_id,
                        CommandId::new(number).map_err(debug)?,
                    ),
                    npc: "oteryn:npc.charos".into(),
                    trigger: NpcRuleTrigger::Say,
                    message: message.into(),
                    topic,
                    transition_key: format!("oteryn:quest-npc/measuring-tibia/charos/{branch}"),
                })
            };
            let mut slot = owner.revision_sequencer.acquire(fence.character_id).await;
            let start = slot
                .commit_npc_program(
                    owner.root,
                    owner.character,
                    owner.holder,
                    &permit,
                    fence,
                    request(100, "enrol")?,
                    catalogue.clone(),
                    &items,
                    &Premium,
                )
                .await
                .map_err(debug)?;
            assert!(matches!(
                start.transition,
                QuestTransitionOutcome::Committed(_)
            ));
            assert!(
                owner
                    .root
                    .read_npc_cyclopedia_areas(owner.character, owner.holder, fence, &membership)
                    .await
                    .is_err()
            );

            for (index, threshold) in [10, 15, 20].into_iter().enumerate() {
                let branch = format!("report-{threshold}");
                let number = 101 + u64::try_from(index)? * 3;
                seed_progress(&h, &pairs[..threshold], false).await?;
                let blocked = slot
                    .commit_npc_program(
                        owner.root,
                        owner.character,
                        owner.holder,
                        &permit,
                        fence,
                        request(number, &branch)?,
                        catalogue.clone(),
                        &items,
                        &Premium,
                    )
                    .await
                    .map_err(debug)?;
                assert!(blocked.read_only);
                let refusal = if count_dialogue {
                    "not enough"
                } else {
                    "Keep surveying"
                };
                assert!(blocked.reply.join(" ").contains(refusal));
                assert_eq!(grant_count(&h).await?, i64::try_from(index)?);

                seed_progress(&h, &pairs[..threshold], true).await?;
                let claim = request(number + 1, &branch)?;
                if threshold == 20 {
                    sqlx::raw_sql("CREATE FUNCTION refuse_survey_addon() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN RETURN NULL; END $$;
                        CREATE TRIGGER refuse_survey_addon BEFORE INSERT ON game_account_appearance_unlock_receipts
                        FOR EACH ROW WHEN (NEW.unlock_key = 'oteryn:outfit.discoverer/quest-grant/2')
                        EXECUTE FUNCTION refuse_survey_addon()").execute(&h.pool).await?;
                    assert!(
                        slot.commit_npc_program(
                            owner.root,
                            owner.character,
                            owner.holder,
                            &permit,
                            fence,
                            claim.clone(),
                            catalogue.clone(),
                            &items,
                            &Premium
                        )
                        .await
                        .is_err()
                    );
                    assert_eq!(grant_count(&h).await?, 2);
                    let complete: bool = sqlx::query_scalar(
                        "SELECT completed_character_revision IS NOT NULL
                        FROM game_character_quest_states WHERE quest_key=$1",
                    )
                    .bind(QUEST)
                    .fetch_one(&h.pool)
                    .await?;
                    assert!(!complete);
                    sqlx::raw_sql("DROP TRIGGER refuse_survey_addon ON game_account_appearance_unlock_receipts;
                        DROP FUNCTION refuse_survey_addon()").execute(&h.pool).await?;
                }
                let granted = slot
                    .commit_npc_program(
                        owner.root,
                        owner.character,
                        owner.holder,
                        &permit,
                        fence,
                        claim.clone(),
                        catalogue.clone(),
                        &items,
                        &Premium,
                    )
                    .await
                    .map_err(debug)?;
                assert!(matches!(
                    granted.transition,
                    QuestTransitionOutcome::Committed(_)
                ));
                let replay = slot
                    .commit_npc_program(
                        owner.root,
                        owner.character,
                        owner.holder,
                        &permit,
                        fence,
                        claim,
                        catalogue.clone(),
                        &items,
                        &Premium,
                    )
                    .await
                    .map_err(debug)?;
                assert!(matches!(
                    replay.transition,
                    QuestTransitionOutcome::AlreadyCommitted(_)
                ));
                assert_eq!(grant_count(&h).await?, i64::try_from(index + 1)?);
            }
            let repeat = slot
                .commit_npc_program(
                    owner.root,
                    owner.character,
                    owner.holder,
                    &permit,
                    fence,
                    request(111, "report-20")?,
                    catalogue,
                    &items,
                    &Premium,
                )
                .await
                .map_err(debug)?;
            assert!(repeat.read_only);
            if count_dialogue {
                assert!(repeat.reply.join(" ").contains("already gained"));
            }
            assert_eq!(grant_count(&h).await?, 3);
            let journal: (i64, i64) = sqlx::query_as("SELECT
                (SELECT count(*) FROM game_character_quest_states WHERE quest_key=$1 AND completed_character_revision IS NOT NULL),
                (SELECT count(*) FROM game_quest_npc_program_receipts WHERE transition_key LIKE 'oteryn:quest-npc/measuring-tibia/charos/%')")
                .bind(QUEST).fetch_one(&h.pool).await?;
            assert_eq!(journal, (1, 4));
            let achievements: i64 = sqlx::query_scalar("SELECT count(*) FROM game_account_achievements
                WHERE achievement_key IN ('oteryn:achievement/widely_travelled', 'oteryn:achievement/measuring_the_world')")
                .fetch_one(&h.pool).await?;
            assert_eq!(achievements, 2);
            Ok(())
        })
    })
}

async fn seed_progress(h: &Harness, pairs: &[(u32, u32)], complete: bool) -> TestResult {
    let mut subareas = serde_json::Map::new();
    for (index, (_, child)) in pairs.iter().enumerate() {
        for (id, discovered) in [
            (*child, true),
            (*child + 100, complete || index + 1 < pairs.len()),
        ] {
            subareas.insert(
                id.to_string(),
                serde_json::json!({"discovered":discovered,"exploration":null}),
            );
        }
    }
    let progress = serde_json::json!({
        "legacy":{"discovered":false,"exploration":null},
        "subareas":subareas,
    });
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO game_character_cyclopedia(character_id,bundle_digest,catalogue_digest,progress,occurrence)
        VALUES(encode($1,'hex')::uuid,$2,$2,$3::text::jsonb,encode($4,'hex')::uuid)
        ON CONFLICT(character_id) DO UPDATE SET progress=EXCLUDED.progress")
        .bind(id(41).as_slice())
        .bind(crate::domain::cyclopedia::BasicArea::content_digest().as_slice())
        .bind(progress.to_string()).bind(id(80).as_slice())
        .execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}

async fn grant_count(h: &Harness) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT count(*) FROM game_account_appearance_unlocks
        WHERE unlock_key LIKE 'oteryn:outfit.discoverer/quest-grant/%'",
    )
    .fetch_one(&h.pool)
    .await?)
}
