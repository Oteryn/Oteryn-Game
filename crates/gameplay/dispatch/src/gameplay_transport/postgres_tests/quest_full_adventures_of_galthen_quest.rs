//! Slice. The opening has no Galthen dialogue binding. The tree is independently
//! usable in Crystal 201189f8 actions_galthens_tree.lua, without quest storage.
use super::{
    TestResult,
    classic_quests_fixtures::{install_positions, talk},
    npc_placement_fixtures::published,
    qengine_rewards_fixtures::talk_outcome,
    quest_world_callbacks_fixtures::{callback, scenario, scenario::quest_npc_scenario},
};
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use std::time::Instant;

const KESAR: &str = "oteryn:npc.kesar_the_younger_day";

fn throne() -> TestResult<Position> {
    let row = published(KESAR)?.ok_or("Kesar placement")?;
    let cell = &row["cell"];
    Ok(Position {
        x: u16::try_from(cell["x"].as_u64().ok_or("Kesar x")?)?,
        y: u16::try_from(cell["y"].as_u64().ok_or("Kesar y")?)?,
        floor: -i8::try_from(cell["floor"].as_u64().ok_or("Kesar floor")?)?,
    })
}

fn play() -> TestResult {
    // Premium and the forest's entry level, with no prior quests or boss wins.
    let level = callback("galthen-forest-entry")?
        .minimum_level
        .ok_or("forest level")?;
    quest_npc_scenario(throne()?, Some(level), true, 16, |owner, admitted, h| {
        Box::pin(async move {
            let [king] = install_positions(owner, admitted, [KESAR], [throne()?]).await?;
            assert!(!talk(owner, admitted, king, 601, "hi").await?.is_empty());
            // Fandom Lost Queen starts with this word. The advisor base reward
            // uses the same word but requires the first Yselda victory.
            let reply = talk_outcome(owner, admitted, king, 602, "yselda").await?;
            assert!(!reply.inventory_changed);
            eprintln!("Kesar before Yselda victory: {:?}", reply.disposition);
            let tree = callback("galthen-tree")?;
            let state: (i64, i64, i64) = sqlx::query_as(
                "SELECT (SELECT count(*) FROM game_character_quest_tracks WHERE quest_key=$1),
                        (SELECT count(*) FROM game_character_quest_receipts WHERE quest_key=$1),
                        (SELECT count(*) FROM game_account_appearance_unlocks
                         WHERE unlock_key LIKE 'oteryn:outfit.royal_bounacean_advisor/quest-grant/%')",
            )
            .bind(&tree.quest)
            .fetch_one(&h.pool)
            .await?;
            assert_eq!(state, (0, 0, 0));
            Ok(())
        })
    })?;

    // A fresh map at the dead tree, not a simulated VBOX teleport. The shared
    // wire exercise checks the nested box, landing, persisted clock, identical
    // command replay and a second visit with two transfers but only one mint.
    let tree = callback("galthen-tree")?;
    let reward = tree.item_reward().as_ref().ok_or("satchel")?;
    assert_eq!(reward.item, "oteryn:item.tibia.i36813");
    let [child] = reward.contents.as_slice() else {
        return Err("expected the artefact box inside the satchel".into());
    };
    assert_eq!(child.item, "oteryn:item.tibia.i36810");
    // Crystal actions_galthens_tree.lua:5-6 creates one of each.
    assert_eq!((reward.count, child.count), (1, 1));
    assert!(reward.additional.is_empty() && reward.backpack_outputs.is_empty());
    let source = tree.selector.native.ok_or("dead tree")?;
    scenario("galthen-tree#cooldown", source.position, false)
}

#[test]
fn kesar_and_satchel_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "galthen-opening",
        256 << 20,
        play,
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED galthen-opening duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}
