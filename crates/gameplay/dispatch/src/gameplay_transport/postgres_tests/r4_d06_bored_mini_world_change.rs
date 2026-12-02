//! Qualify the source-bound opening dialogue without completing the held encounter.
use super::classic_quests_fixtures::install;
use super::fixture::{Harness, debug, id, run};
use super::qengine_rewards_fixtures::{talk, talk_outcome};
use super::{Dependencies, TestResult};
use crate::foundation::WorldId;
use oteryn_gameplay_quests::quest::loader::load_embedded_quest_state;
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;
use std::sync::Arc;

const QUEST: &str = "oteryn:quest.bored_mini_world_change";
const TRACK: &str = "oteryn:quest-progress/chosen-source/bored_mini_world_change/s1";
const EVENT: &str = "oteryn:quest-reward/r4-d06-bored-wyda-mission";

#[test]
fn r4_d06_wyda_mission_refuses_other_speaker_and_survives_owner_restart() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("r4-d06-wyda-mission", || {
        run(async |admin| {
            let h = Harness::create_with_admission_seed(admin, "r4_d06_wyda", true, false).await?;
            let result = exercise(&h).await;
            h.cleanup().await?;
            result
        })
    })
}

async fn exercise(h: &Harness) -> TestResult {
    super::prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let world = WorldId::decode(&id(42)).map_err(debug)?;

    for restarting in [false, true] {
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let (controller, pin) =
            super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                world,
                "content-1",
            )?;
        let deps = Dependencies::with_content_and_capacity(
            pin.into_channel_pin(),
            crate::content::qualify_native_entry_room(world).map_err(debug)?,
            crate::spell::cast::v1_spell_book().map_err(debug)?,
            3,
        )?;
        deps.runtime
            .lock()
            .await
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        let mut owner = deps.owner(h, &authority);
        owner.active_generation = Some(controller.active().ok_or("active generation")?);
        let loaded = load_embedded_quest_state("content-1").map_err(debug)?;
        assert!(loaded.catalogue().transition(EVENT).is_some());
        owner.quest_catalogue = Some(Arc::new(loaded.catalogue().clone()));

        let mut admitted = deps.admitted;
        owner
            .refresh_quest_session(admitted.game_session_id, true)
            .await;
        let [wyda, carlos] =
            install(&owner, &admitted, ["oteryn:npc.wyda", "oteryn:npc.carlos"]).await?;
        super::qd_world_fixtures::select_talk_capabilities(&owner, &mut admitted, &[3, 6])?;

        if restarting {
            assert_eq!(snapshot(h).await?, (1, 1, false));
            talk(&mut owner, &mut admitted, wyda, 9101, "hi").await?;
            talk(&mut owner, &mut admitted, wyda, 9102, "quest").await?;
        } else {
            talk(&mut owner, &mut admitted, carlos, 9001, "hi").await?;
            talk(&mut owner, &mut admitted, carlos, 9002, "mission").await?;
            assert_eq!(snapshot(h).await?, (0, 0, false));
            talk(&mut owner, &mut admitted, carlos, 9003, "bye").await?;
            talk(&mut owner, &mut admitted, wyda, 9004, "hi").await?;
            let outcome = talk_outcome(&mut owner, &mut admitted, wyda, 9005, "mission").await?;
            assert_eq!(outcome.disposition, NpcIntentDisposition::Ok);
            assert_eq!(
                snapshot(h).await?,
                (1, 1, false),
                "Wyda's live mission talk must advance the opening and write exactly one receipt"
            );
            assert!(outcome.conversation.is_some_and(|reply| {
                reply.lines.iter().any(|line| {
                    line == "If you’re looking for something to do, bring me a Blood Herb."
                })
            }));
            talk(&mut owner, &mut admitted, wyda, 9005, "mission").await?;
        }
        assert_eq!(snapshot(h).await?, (1, 1, false));
    }
    Ok(())
}

async fn snapshot(h: &Harness) -> TestResult<(i64, i64, bool)> {
    Ok(sqlx::query_as(
        "SELECT coalesce((SELECT value FROM game_character_quest_tracks WHERE track_key=$1),0),
                (SELECT count(*) FROM game_character_quest_receipts WHERE transition_key=$2),
                EXISTS(SELECT 1 FROM game_character_quest_states
                       WHERE quest_key=$3 AND completed_character_revision IS NOT NULL)",
    )
    .bind(TRACK)
    .bind(EVENT)
    .bind(QUEST)
    .fetch_one(&h.pool)
    .await?)
}
