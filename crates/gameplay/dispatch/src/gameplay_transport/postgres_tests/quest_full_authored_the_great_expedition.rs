//! Slice through volunteering. The fixture seats the unplaced Piers beside the player.
//! Only level is prepared. There are no published wharf targets for the next USE.
use super::fixture::{Harness, debug};
use super::qengine_rewards_fixtures::talk_outcome;
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use crate::durability::character_authority::ReconciledCharacterAuthority;
use oteryn_gameplay_quests::quest::{authored_bindings, loader::load_embedded_quest_state};
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;
use std::{sync::Arc, time::Instant};

#[test]
fn piers_volunteer_slice() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "piers_volunteer",
        256 << 20,
        || {
            super::full_world_support::world_scenario!(
                "piers_volunteer",
                |h,
                 _request,
                 seal,
                 authority,
                 world_id,
                 _native,
                 _world,
                 _cells,
                 _room,
                 _pin,
                 _deps,
                 actor,
                 session,
                 owner,
                 _fence,
                 admitted| {
                    let result = play(&mut owner, &mut admitted, &h, &authority).await;
                    drop(owner);
                    drop(authority);
                    drop(seal);
                    h.cleanup().await?;
                    result
                }
            )
        },
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED piers_volunteer_slice duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

async fn play(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    authority: &ReconciledCharacterAuthority<'_, '_>,
) -> TestResult {
    let shard: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../content/quests/definitions/quests-00300-00351.json"
    ))?;
    let definition = shard["records"]
        .as_array()
        .ok_or("quest records")?
        .iter()
        .map(|r| &r["definition"])
        .find(|q| q["display_name"] == "The Great Expedition")
        .ok_or("expedition")?;
    let quest = definition["identity"]["key"].as_str().ok_or("quest key")?;
    let recipe = &definition["recipe"];
    let level = u32::try_from(
        recipe["requirements"]["min_level"]
            .as_u64()
            .ok_or("level")?,
    )?;
    let duck = recipe["reward_intents"][0]["item"]["key"]
        .as_str()
        .ok_or("duck")?;
    let loaded = load_embedded_quest_state("content-1").map_err(debug)?;
    let opening = loaded
        .catalogue()
        .authored_bindings()
        .ok_or("bindings")?
        .reward_callbacks()
        .find(|c| c.quest == quest && c.keywords.iter().any(|k| k == "help"))
        .ok_or("volunteer callback")?;
    assert_eq!(opening.npc, "oteryn:npc.proprietor_piers");
    assert!(authored_bindings::native_dialogue_npcs()?.contains(&opening.npc));
    assert_eq!(opening.minimum_level, Some(level));
    let [step] = opening.storage.as_slice() else {
        return Err("volunteer track".into());
    };
    owner.quest_catalogue = Some(Arc::new(loaded.catalogue().clone()));
    owner.admit_quest_session(admitted).await;
    let [piers] = super::classic_quests_fixtures::install(owner, admitted, [&opening.npc]).await?;
    let progress = async || -> TestResult<(Option<i64>, i64, i64, i64)> {
        Ok(sqlx::query_as("SELECT
            (SELECT value FROM game_character_quest_tracks WHERE quest_key=$1 AND track_key=$2),
            count(*), count(*) FILTER (WHERE completes),
            (SELECT coalesce(sum(quantity),0)::bigint FROM game_item_instances WHERE lifecycle=1 AND definition_production_key=$3)
            FROM game_character_quest_receipts WHERE quest_key=$1")
            .bind(quest).bind(&step.track).bind(duck).fetch_one(&h.pool).await?)
    };
    let hi = talk_outcome(owner, admitted, piers, 1, "hi").await?;
    assert_eq!(hi.disposition, NpcIntentDisposition::Ok);
    assert!(
        hi.conversation
            .ok_or("greeting")?
            .lines
            .iter()
            .any(|line| line.contains("Great Expedition"))
    );
    assert_eq!(
        talk_outcome(owner, admitted, piers, 2, "help")
            .await?
            .disposition,
        NpcIntentDisposition::Rejected
    );
    assert_eq!(progress().await?, (None, 0, 0, 0));
    super::qengine_outfit_stories_fixtures::earn_level(owner, admitted, authority, level).await?;
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;
    let accepted = talk_outcome(owner, admitted, piers, 3, "help").await?;
    assert_eq!(accepted.disposition, NpcIntentDisposition::Ok);
    assert_eq!(
        accepted.conversation.ok_or("assignment")?.lines,
        opening.reply
    );
    assert_eq!(progress().await?, (Some(1), 1, 0, 0));
    assert_eq!(
        talk_outcome(owner, admitted, piers, 4, "help")
            .await?
            .disposition,
        NpcIntentDisposition::Rejected
    );
    assert_eq!(progress().await?, (Some(1), 1, 0, 0));
    Ok(())
}
