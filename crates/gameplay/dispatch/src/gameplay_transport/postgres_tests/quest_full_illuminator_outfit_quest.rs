//! Slice at Wyrdin. Prepare level, Premium, location and two traded tokens.
//! Between the Lines has no final report yet. Never manufacture its completion.
use super::classic_quests_fixtures::{install_positions, talk, talk_expecting};
use super::fixture::Harness;
use super::qengine_voucher_stories_fixtures::{mint_at, quantity, use_native};
use super::quest_world_callbacks_fixtures::scenario::quest_npc_scenario;
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use oteryn_gameplay_quests::quest::{reward_callbacks, world_callbacks::Position};
use oteryn_protocol_oteryn::{npc_service::NpcIntentDisposition, world_object::UseDisposition};
use serde_json::Value;
use std::time::Instant;

fn definition() -> TestResult<Value> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let shard: Value = serde_json::from_slice(&std::fs::read(
        root.join("content/quests/definitions/quests-00200-00299.json"),
    )?)?;
    let record = shard["records"]
        .as_array()
        .ok_or("quest records")?
        .iter()
        .find(|r| r["definition"]["display_name"] == "Illuminator Outfit Quest")
        .ok_or("singular Illuminator definition")?;
    Ok(record["definition"].clone())
}

fn wyrdin() -> TestResult<Position> {
    let row =
        super::npc_placement_fixtures::published("oteryn:npc.wyrdin")?.ok_or("Wyrdin placement")?;
    let mut at: Position = serde_json::from_value(row["cell"].clone())?;
    at.floor = -at.floor;
    Ok(at)
}

#[test]
fn illuminator_requires_between_the_lines() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let name = "illuminator_requires_between_the_lines";
    let start = Instant::now();
    let result =
        super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(name, 256 << 20, || {
            let requirements = &definition()?["requirements"];
            assert_eq!(requirements["premium"], true);
            let level = serde_json::from_value(requirements["min_level"].clone())?;
            assert_eq!(level, 250);
            quest_npc_scenario(wyrdin()?, Some(level), true, 16, |owner, admitted, h| {
                Box::pin(play(owner, admitted, h))
            })
        });
    eprintln!(
        "POSTGRES_CASE_COMPLETED {name} duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

async fn play(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    let data = definition()?;
    let quest = data["identity"]["key"].as_str().ok_or("quest key")?;
    let report = reward_callbacks::load()?
        .into_iter()
        .find(|r| r.key.ends_with("/between-the-lines-wyrdin-pages"))
        .ok_or("Wyrdin book report")?;
    super::qd_world_fixtures::select_talk_capabilities(
        owner,
        admitted,
        &[3, 4, 6, 11, 15, 18, 25],
    )?;
    assert!(
        owner
            .session_premium_gate(admitted.game_session_id)
            .await
            .premium_current()
    );
    let at = wyrdin()?;
    assert_eq!(report.npc, "oteryn:npc.wyrdin");
    let [npc] = install_positions(owner, admitted, [&report.npc], [at]).await?;
    assert_eq!(
        talk(owner, admitted, npc, 601, "hi").await?,
        ["Hello, what brings you here?"]
    );
    for id in [602, 603] {
        talk_expecting(
            owner,
            admitted,
            npc,
            id,
            "book",
            NpcIntentDisposition::Rejected,
        )
        .await?;
        unearned(h, quest, &report.quest).await?;
    }
    // Neither addon can substitute for the missing base outfit.
    let tokens = &data["data_reconciliation"]["resolutions"][0]["value"]["item_ids_by_addon"];
    let mut ordinal = 800;
    for slot in ["1", "2"] {
        let item = serde_json::from_value(tokens[slot].clone())?;
        mint_at(owner, admitted, item, 1, &mut ordinal, at).await?;
        use_native(owner, admitted, item, UseDisposition::Rejected).await?;
        assert_eq!(quantity(h, item).await?, 1);
        unearned(h, quest, &report.quest).await?;
    }
    eprintln!("Illuminator: premature reports refused, shell and horn retained, no grants");
    Ok(())
}

async fn unearned(h: &Harness, quest: &str, parent: &str) -> TestResult {
    let granted: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM game_character_quest_states
                       WHERE quest_key IN ($1,$2) AND completed_character_revision IS NOT NULL)
         OR EXISTS(SELECT 1 FROM game_quest_reward_sources)
         OR EXISTS(SELECT 1 FROM game_account_appearance_unlock_receipts)
         OR EXISTS(SELECT 1 FROM game_account_achievements WHERE achievement_key='oteryn:achievement/illuminator')"
    ).bind(quest).bind(parent).fetch_one(&h.pool).await?;
    assert!(!granted, "premature completion or reward");
    Ok(())
}
