//! Crystal 201189f8 percybald.lua:150-226 and Fandom Royal Costume Outfits Quest/Spoiler.
//! Prepare carrying level and bought tokens only. The Memorial item still routes to Golden.
use super::{
    AdmittedSession, ComposedFreshAdmission, TestResult,
    classic_quests_fixtures::{install_positions, talk},
    fixture::Harness,
    qengine_outfit_stories_fixtures::{quantity, select_outfit_capabilities, supply},
    qengine_rewards_fixtures::{counts, wire_conversation},
    quest_world_callbacks_fixtures::scenario::quest_npc_scenario,
};
use oteryn_gameplay_quests::quest::{
    npc_magic::Target,
    reward_callbacks::{RewardCallback, embedded_callbacks},
    world_callbacks::Position,
};
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;
use std::time::Instant;

fn reward(part: &str) -> TestResult<&'static RewardCallback> {
    let key = format!("oteryn:quest-reward/l4-royal-costume-{part}");
    embedded_callbacks()?
        .iter()
        .find(|row| row.key == key)
        .ok_or_else(|| key.into())
}

fn placement() -> TestResult<Position> {
    let source: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/world/npc-placements/placements-00500-00999.json"
    )))?;
    let npc = &reward("base")?.npc;
    let row = source["records"]
        .as_array()
        .ok_or("placements")?
        .iter()
        .map(|r| &r["declaration"])
        .find(|r| r["npc"] == *npc)
        .ok_or("costume vendor")?;
    let mut cell: Position = serde_json::from_value(row["cell"].clone())?;
    cell.floor = -cell.floor;
    Ok(cell)
}

#[test]
fn royal_costume_donations_through_crown() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let name = "royal-costume-donations";
    let result =
        super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(name, 256 << 20, || {
            quest_npc_scenario(placement()?, Some(200), false, 16, |owner, a, h| {
                Box::pin(play(owner, a, h))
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
    a: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    owner.quest_catalogue = Some(super::quest_container_chests_fixtures::embedded_catalogue()?);
    owner.refresh_quest_session(a.game_session_id, false).await;
    select_outfit_capabilities(owner, a)?;
    let base = reward("base")?;
    let at = placement()?;
    let [npc] = install_positions(owner, a, [&base.npc], [at]).await?;
    let started: i64 =
        sqlx::query_scalar("SELECT count(*) FROM game_character_quest_states WHERE quest_key=$1")
            .bind(&base.quest)
            .fetch_one(&h.pool)
            .await?;
    assert_eq!(started, 0);
    assert!(!talk(owner, a, npc, 600, "hi").await?.is_empty());
    let prompt = talk(owner, a, npc, 601, "addon").await?.join(" ");
    assert!(
        prompt.ends_with('?'),
        "ask for confirmation before listing pieces: {prompt}"
    );
    let menu = talk(owner, a, npc, 602, "yes").await?.join(" ");
    assert!(
        ["armor", "shield", "crown", "30,000", "25,000"]
            .iter()
            .all(|word| menu.contains(word)),
        "{menu}"
    );

    let mut bags = Vec::new();
    let mut occurrence = 500;
    for (part, word, stage, mask) in [
        ("base", "armor", 1, 0),
        ("shield", "shield", 2, 1),
        ("crown", "crown", 3, 3),
    ] {
        let row = reward(part)?;
        assert_eq!(row.quest, base.quest);
        // Crystal 201189f8 percybald.lua:170,186,205 targets the donating player.
        let [cue] = row.magic_effects.as_slice() else {
            return Err("expected one Royal Costume donation effect".into());
        };
        assert_eq!(cue.target, Target::Player);
        assert_eq!(cue.effect_id(), Some(171));
        let [silver, gold] = row.take.as_slice() else {
            return Err("two token currencies".into());
        };
        supply(owner, a, h, silver, &mut bags, &mut occurrence).await?;
        let before = counts(h).await?;
        let silver_before = quantity(h, &silver.item).await?;
        let words = vec!["hi", "outfit", "yes", word, "yes"];
        if stage == 1 {
            let (result, _, _) =
                wire_conversation(owner, a, npc, row, false, words.clone()).await?;
            assert_eq!(result, NpcIntentDisposition::Rejected, "missing gold");
            assert_eq!(counts(h).await?, before);
            assert_eq!(quantity(h, &silver.item).await?, silver_before);
        }
        supply(owner, a, h, gold, &mut bags, &mut occurrence).await?;
        let gold_before = quantity(h, &gold.item).await?;
        let (result, catalogues, _) = wire_conversation(owner, a, npc, row, true, words).await?;
        assert_eq!(result, NpcIntentDisposition::Ok);
        assert_eq!(
            quantity(h, &silver.item).await?,
            silver_before - i64::from(silver.count)
        );
        assert_eq!(
            quantity(h, &gold.item).await?,
            gold_before - i64::from(gold.count)
        );
        let outfit = &base.outfit.as_ref().ok_or("costume")?.outfit;
        let granted = catalogues
            .last()
            .and_then(|c| c.outfits.iter().find(|o| o.key == *outfit))
            .ok_or("costume refresh")?;
        assert_eq!(granted.permitted_addons, mask);
        assert_eq!(counts(h).await?.3, before.3 + 1);
        let value: i64 =
            sqlx::query_scalar("SELECT value FROM game_character_quest_tracks WHERE track_key=$1")
                .bind(&base.storage[0].track)
                .fetch_one(&h.pool)
                .await?;
        assert_eq!(value, stage);
        let completed: bool = sqlx::query_scalar(
            "SELECT completed_character_revision IS NOT NULL
             FROM game_character_quest_states WHERE quest_key=$1",
        )
        .bind(&base.quest)
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(completed, stage == 3);
    }
    // A fresh, fully funded request must fail the stage gate, even with a new command ID.
    let crown = reward("crown")?;
    let mut balances = Vec::new();
    for token in &crown.take {
        supply(owner, a, h, token, &mut bags, &mut occurrence).await?;
        balances.push(quantity(h, &token.item).await?);
    }
    let paid = counts(h).await?;
    for (id, word) in (700..).zip(["hi", "outfit", "yes", "crown", "yes"]) {
        let reply = super::qengine_rewards_fixtures::talk_outcome(owner, a, npc, id, word).await?;
        if word == "crown" {
            assert!(
                reply.conversation.is_none_or(|c| c.lines.is_empty()),
                "no second crown quote"
            );
        }
    }
    assert_eq!(counts(h).await?, paid);
    for (token, balance) in crown.take.iter().zip(balances) {
        assert_eq!(quantity(h, &token.item).await?, balance);
    }
    let receipts: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_character_quest_receipts WHERE quest_key=$1 AND completes",
    )
    .bind(&base.quest)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(receipts, 1);
    let fence = owner
        .current_quest_fence(a.game_session_id)
        .await
        .map_err(|_| "fence")?
        .ok_or("reader")?
        .item_fence();
    let name: String = sqlx::query_scalar(
        "SELECT name FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(fence.character_id.as_bytes().as_slice())
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(
        owner
            .root
            .quest_memorial_names(owner.holder, fence, base.quest.clone())
            .await?,
        [name]
    );
    eprintln!("ROYAL_COSTUME_POSTGRES verified all three grants and durable completion");
    Ok(())
}
