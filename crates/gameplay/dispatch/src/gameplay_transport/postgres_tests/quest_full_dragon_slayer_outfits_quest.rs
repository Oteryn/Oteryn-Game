//! The authored recipe ends at the base outfit. Premium and the two traded
//! scale stacks are prepared. Only NPC commands and native deaths advance it.
use super::{
    AdmittedSession, ComposedFreshAdmission, TestResult,
    fixture::{Harness, debug},
    qengine_rewards_fixtures::wire_reward,
    qengine_voucher_stories_fixtures::{mask, mint_at, quantity},
};
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_quests::quest::{
    native_kills::COUNTERS, reward_callbacks, world_callbacks::Position,
};
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;
use serde_json::Value;
use std::time::Instant;

const QUEST: &str = "oteryn:quest.authored.dragon_slayer_outfits_quest";

fn cyclops(npc: &str) -> TestResult<Position> {
    let placements: Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/world/npc-placements/placements-00000-00055.json"
    )))?;
    let row = placements["records"]
        .as_array()
        .ok_or("placements")?
        .iter()
        .find(|r| r["declaration"]["npc"] == npc)
        .ok_or("Cyclops placement")?;
    let mut at: Position = serde_json::from_value(row["declaration"]["cell"].clone())?;
    at.floor = -at.floor;
    Ok(at)
}

#[test]
fn dragon_slayer_base_outfit_journey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result =
        super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(QUEST, 256 << 20, || {
            let callbacks = reward_callbacks::embedded_callbacks()?;
            let trial = callbacks
                .iter()
                .find(|c| c.quest == QUEST && c.outfit.is_none())
                .ok_or("trial")?;
            let at = cyclops(&trial.npc)?;
            super::quest_world_callbacks_fixtures::scenario::quest_npc_scenario(
                Position { y: at.y - 1, ..at },
                None,
                true,
                16,
                |owner, admitted, h| Box::pin(play(owner, admitted, h)),
            )
        });
    eprintln!(
        "POSTGRES_CASE_COMPLETED {QUEST} duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

async fn track(h: &Harness, key: &str) -> TestResult<i64> {
    Ok(
        sqlx::query_scalar("SELECT value FROM game_character_quest_tracks WHERE track_key=$1")
            .bind(key)
            .fetch_one(&h.pool)
            .await?,
    )
}

async fn play(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    let definitions: Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/quests/definitions/quests-00300-00351.json"
    )))?;
    let row = definitions["records"]
        .as_array()
        .ok_or("definitions")?
        .iter()
        .find(|r| r["definition"]["identity"]["key"] == QUEST)
        .ok_or("quest")?;
    let recipe = &row["definition"]["recipe"];
    let [_, dragons, lords, green, red, _] =
        recipe["stages"].as_array().ok_or("stages")?.as_slice()
    else {
        return Err("expected six trial stages".into());
    };
    let callbacks = reward_callbacks::embedded_callbacks()?;
    let mut trial = callbacks.iter().filter(|c| c.quest == QUEST);
    let start = trial
        .clone()
        .find(|c| c.outfit.is_none())
        .ok_or("acceptance")?;
    let report = trial.find(|c| c.outfit.is_some()).ok_or("report")?;
    assert_eq!(start.npc, report.npc);
    assert!(start.requires_premium && report.requires_premium);
    let outfit = report.outfit.as_ref().ok_or("base outfit")?;
    assert_eq!(outfit.outfit, "oteryn:outfit.dragon_slayer");
    assert_eq!(outfit.addons, 0);
    assert!(report.give.is_none() && report.achievement.is_none());

    super::qd_world_fixtures::select_talk_capabilities(
        owner,
        admitted,
        &[3, 4, 6, 11, 15, 18, 25],
    )?;
    owner
        .states
        .chat
        .admit(admitted.game_session_id, "Trial witness", owner.owner_now());
    let at = cyclops(&start.npc)?;
    let [npc] =
        super::classic_quests_fixtures::install_positions(owner, admitted, [&start.npc], [at])
            .await?;
    owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .ok_or("native policies")?
        .install_companion_policies(&mut *owner.runtime.lock().await)
        .map_err(debug)?;

    assert_eq!(
        wire_reward(owner, admitted, npc, start, true).await?.0,
        NpcIntentDisposition::Ok
    );
    let phase = &start.storage.first().ok_or("phase")?.track;
    assert_eq!(track(h, phase).await?, 1);
    let mut command = 20000;
    for stage in [dragons, lords] {
        let name = stage["targets"][0].as_str().ok_or("kill target")?;
        let creature = format!(
            "oteryn:creature.{}",
            name.to_ascii_lowercase().replace(' ', "_")
        );
        let counter = COUNTERS
            .iter()
            .find(|c| c.quest == QUEST && c.creature == creature)
            .ok_or("native counter")?;
        assert_eq!(counter.gate, phase);
        assert_eq!(stage["count"], counter.maximum);
        for expected in 1..=counter.maximum {
            super::creature_death_fixtures::death(owner, admitted, counter.creature, command)
                .await?;
            command += 1;
            assert_eq!(track(h, counter.track).await?, expected);
        }
    }
    assert_eq!(report.take.len(), 2);
    // Carry enough for two reports so inventory cannot explain the replay refusal.
    let mut ordinal = 30000;
    let mut costs = Vec::new();
    for stage in [green, red] {
        let item = report
            .take
            .iter()
            .find(|i| stage["target_items"][0]["item"]["key"] == i.item)
            .ok_or("scale")?;
        assert_eq!(stage["count"], item.count);
        let id = item
            .item
            .strip_prefix("oteryn:item.tibia.i")
            .ok_or("item id")?
            .parse()?;
        let before = quantity(h, id).await?;
        let prepared = item.count.checked_mul(2).ok_or("scale quantity")?;
        mint_at(owner, admitted, id, prepared, &mut ordinal, at).await?;
        let carried = before + i64::from(prepared);
        assert_eq!(quantity(h, id).await?, carried);
        costs.push((id, carried - i64::from(item.count)));
        if stage == green {
            assert_eq!(
                wire_reward(owner, admitted, npc, report, false).await?.0,
                NpcIntentDisposition::Rejected
            );
            assert_eq!(track(h, phase).await?, 1);
            assert_eq!(quantity(h, id).await?, carried, "missing red scales");
        }
    }
    for expected in [NpcIntentDisposition::Ok, NpcIntentDisposition::Rejected] {
        assert_eq!(
            wire_reward(
                owner,
                admitted,
                npc,
                report,
                expected == NpcIntentDisposition::Ok
            )
            .await?
            .0,
            expected
        );
        assert_eq!(track(h, phase).await?, 2);
        mask(owner, admitted, &outfit.outfit, 0).await?;
        for &(id, remaining) in &costs {
            assert_eq!(quantity(h, id).await?, remaining);
        }
        let grants: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_quest_reward_sources WHERE transition_key=$1",
        )
        .bind(&report.key)
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(grants, 1);
        let unlocks: Vec<String> = sqlx::query_scalar(
            "SELECT unlock_key FROM game_account_appearance_unlock_receipts WHERE source_kind='quest' LIMIT 2",
        )
        .fetch_all(&h.pool)
        .await?;
        assert_eq!(unlocks, [outfit.grant_key(0)]);
    }
    Ok(())
}
