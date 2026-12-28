//! Slice: Newhaven owns the start. Exercise the seven reference offers at Morris
//! without manufacturing progress for a quest excluded from the live catalogue.
use super::classic_quests_fixtures::{install_positions, talk};
use super::fixture::{Harness, debug, run};
use super::{Dependencies, TestResult, prepare_current_session};
use oteryn_gameplay_quests::quest::{
    classic_dialogue, loader::load_embedded_quest_state, world_callbacks::Position,
};
use serde_json::Value;
use std::{sync::Arc, time::Instant};

const NAME: &str = "dawnport_morris";

#[test]
fn morris_missions_stop_at_runtime_exclusion() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result =
        super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(NAME, 256 << 20, scenario);
    eprintln!(
        "POSTGRES_CASE_COMPLETED {NAME} duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

async fn gold(h: &Harness) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT coalesce(sum(quantity),0)::bigint FROM game_item_instances
        WHERE lifecycle=1 AND definition_production_key='oteryn:item.tibia.i3031'",
    )
    .fetch_one(&h.pool)
    .await?)
}

fn scenario() -> TestResult {
    run(async |admin| {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../content/quests");
        let read = |path: &str| -> TestResult<Value> {
            Ok(serde_json::from_slice(&std::fs::read(root.join(path))?)?)
        };
        let facts = read("mechanic-facts/classic-talk.json")?;
        let key = facts["morris"].as_str().ok_or("Morris")?;
        let placement = super::npc_placement_fixtures::published(key)?.ok_or("Morris placement")?;
        let mut at: Position = serde_json::from_value(placement["cell"].clone())?;
        at.floor = -at.floor;
        let starts = read("dawnport-starts.json")?;
        let quest = starts["quests"][0]["quest"].as_str().ok_or("Dawnport")?;
        let offers = read("classic-talk/r4_morris.json")?;
        let rows = offers["rows"].as_array().ok_or("Morris offers")?;
        assert_eq!(
            rows.len(),
            7,
            "Dawnport Quest/Spoiler: four errands and three hunts"
        );

        let h = Harness::create_with_admission_seed(admin, NAME, false, false).await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let deps = Dependencies::new()?;
        // Start beside the published NPC at Fandom's minimum level. No items or Premium.
        let mut player = at;
        player.y += 1;
        deps.runtime
            .lock()
            .await
            .initialize_pinned_test_position(
                deps.actor,
                super::quest_world_callbacks_fixtures::local(player),
            )
            .map_err(debug)?;
        let mut admitted = deps.admitted;
        let mut owner = deps.owner(&h, &authority);
        let (controller, _) =
            super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                admitted.world_id,
                "content-1",
            )?;
        owner.active_generation = Some(controller.active().ok_or("active content")?);
        let loaded = load_embedded_quest_state("content-1").map_err(debug)?;
        let catalogue = loaded.catalogue();
        assert!(catalogue.definition_hash(quest).is_none());
        owner.quest_catalogue = Some(Arc::new(catalogue.clone()));
        owner.admit_progression_session(&mut admitted).await;
        owner.admit_quest_session(&admitted).await;
        super::questpc6_fibula_route_fixtures::level(&owner, &mut admitted, 2).await?;
        let [morris] = install_positions(&owner, &admitted, [key], [at]).await?;
        let character = owner
            .current_quest_fence(admitted.game_session_id)
            .await
            .map_err(|()| "quest fence")?
            .ok_or("character")?
            .character_id;
        let before = h
            .root
            .read_character_quest_state(&authority, character)
            .await
            .map_err(debug)?;
        let coins = gold(&h).await?;
        let greeting = talk(&mut owner, &admitted, morris, 1, "hi").await?;
        let source = oteryn_gameplay_npc::quest_greetings::get(key).ok_or("Morris greeting")?;
        assert_eq!(
            greeting,
            [source.greet.text.as_str()],
            "Morris must be reachable"
        );
        talk(&mut owner, &admitted, morris, 2, "yes").await?;
        let early = h
            .root
            .read_character_quest_state(&authority, character)
            .await
            .map_err(debug)?;
        assert_eq!(early.tracks(), before.tracks(), "yes without an offer");
        assert_eq!(gold(&h).await?, coins);
        let mut id = 2;
        for row in rows.iter().chain(rows.first()) {
            let transition = row["transition"].as_str().ok_or("Morris transition")?;
            assert!(catalogue.transition(transition).is_none(), "{transition}");
            let word = row["offer"]["word"]
                .as_str()
                .or_else(|| row["hunt"]["word"].as_str())
                .ok_or("mission keyword")?;
            let offer = row["offer"]["line"]
                .as_str()
                .or_else(|| row["hunt"]["offer"].as_str())
                .ok_or("offer")?;
            let confirmation = row["line"].as_str().ok_or("confirmation")?;
            for (text, branch) in [(word, offer), ("yes", confirmation)] {
                let reply = classic_dialogue::reply(key, branch).ok_or("source reply")?;
                id += 1;
                let lines = talk(&mut owner, &admitted, morris, id, text).await?;
                assert!(
                    !lines.iter().any(|line| reply.contains(line)),
                    "{word}: {lines:?}"
                );
                let state = h
                    .root
                    .read_character_quest_state(&authority, character)
                    .await
                    .map_err(debug)?;
                assert_eq!(state.tracks(), before.tracks(), "{word}: {text}");
                assert_eq!(gold(&h).await?, coins, "{word}: {text}");
            }
        }
        let receipts: i64 =
            sqlx::query_scalar("SELECT count(*) FROM game_character_quest_receipts")
                .fetch_one(&h.pool)
                .await?;
        assert_eq!(receipts, 0, "excluded requests must not leave receipts");
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await?;
        Ok(())
    })
}
