//! Fandom Golden Outfits Quest/Spoiler and Crystal 201189f8 king_tibianus.lua.
//! Prepare the King at his placement and a funded bank on a free account.
use super::{
    AdmittedSession, ComposedFreshAdmission, TestResult,
    classic_quests_fixtures::{install_positions, talk},
    fixture::Harness,
    item_forge_fusion_fixtures::fixture::{bank, seed_bank},
    qengine_outfit_stories_fixtures::select_outfit_capabilities,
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
    let key = format!("oteryn:quest-reward/l10-golden-{part}");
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
        .ok_or("King Tibianus")?;
    let mut cell: Position = serde_json::from_value(row["cell"].clone())?;
    cell.floor = -cell.floor;
    Ok(cell)
}

#[test]
fn golden_outfits_donations_through_helmet() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let name = "golden-outfits-donations";
    let result =
        super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(name, 256 << 20, || {
            quest_npc_scenario(placement()?, None, false, 16, |owner, a, h| {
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

async fn display_targets(h: &Harness) -> TestResult<Vec<String>> {
    let targets: Vec<String> = sqlx::query_scalar(
        "SELECT game_house_quest_furniture_target(item_instance_id)
         FROM game_reward_claim_inbox_mint_lines WHERE definition_production_key='oteryn:item.tibia.i23398'",
    ).fetch_all(&h.pool).await?;
    Ok(targets)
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
    sqlx::query("INSERT INTO game_type2_audit_activation VALUES(1,now()) ON CONFLICT DO NOTHING")
        .execute(&h.pool)
        .await?;
    assert_eq!(
        talk(owner, a, npc, 600, "hail king").await?,
        ["I greet thee, my loyal subject."]
    );
    let prompt = talk(owner, a, npc, 601, "outfit").await?.join(" ");
    assert!(
        prompt.ends_with("Do you want to make a donation?"),
        "{prompt}"
    );
    let menu = talk(owner, a, npc, 602, "yes").await?.join(" ");
    for word in [
        "armor",
        "boots",
        "helmet",
        "500,000,000",
        "250,000,000",
        "1,000,000,000",
    ] {
        assert!(menu.contains(word), "{menu}");
    }
    let initial = counts(h).await?;
    let (result, _, _) = wire_conversation(
        owner,
        a,
        npc,
        base,
        false,
        vec!["hail king", "outfit", "yes", "armor", "yes"],
    )
    .await?;
    assert_eq!(result, NpcIntentDisposition::Rejected, "unfunded armor");
    assert_eq!(counts(h).await?, initial);
    assert!(display_targets(h).await?.is_empty());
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
    assert!(
        owner
            .root
            .quest_memorial_names(owner.holder, fence, base.quest.clone())
            .await?
            .is_empty()
    );
    seed_bank(h).await?;
    for (part, word, price, stage, mask) in [
        ("base", "armor", 500_000_000, 1, 0),
        ("boots", "boots", 250_000_000, 2, 1),
        ("helmet", "helmet", 250_000_000, 4, 3),
    ] {
        let row = reward(part)?;
        assert_eq!(row.quest, base.quest);
        let [cue] = row.magic_effects.as_slice() else {
            return Err("expected one Golden donation effect".into());
        };
        assert_eq!(cue.target, Target::Player);
        assert_eq!(cue.effect_id(), Some(171));
        let before = counts(h).await?;
        let balance = bank(h).await?;
        let request = if stage == 1 { "outfit" } else { "addon" };
        let words = vec!["hail king", request, "yes", word, "yes"];
        let (result, catalogues, _) = wire_conversation(owner, a, npc, row, true, words).await?;
        assert_eq!(result, NpcIntentDisposition::Ok);
        assert_eq!(bank(h).await?, balance - price);
        let outfit = &base.outfit.as_ref().ok_or("Golden")?.outfit;
        let granted = catalogues
            .last()
            .and_then(|c| c.outfits.iter().find(|o| o.key == *outfit))
            .ok_or("Golden refresh")?;
        assert_eq!(granted.permitted_addons, mask);
        assert_eq!(counts(h).await?.3, before.3 + 1);
        let value: i64 =
            sqlx::query_scalar("SELECT value FROM game_character_quest_tracks WHERE track_key=$1")
                .bind(&base.storage[0].track)
                .fetch_one(&h.pool)
                .await?;
        assert_eq!(value, stage);
        let listed = owner
            .root
            .quest_memorial_names(owner.holder, fence, base.quest.clone())
            .await?;
        assert_eq!(listed.as_slice(), std::slice::from_ref(&name));
        assert_eq!(display_targets(h).await?, ["oteryn:item.tibia.i31510"]);
        let completed: bool = sqlx::query_scalar(
            "SELECT completed_character_revision IS NOT NULL
             FROM game_character_quest_states WHERE quest_key=$1",
        )
        .bind(&base.quest)
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(completed, stage == 4);
    }
    assert_eq!(bank(h).await?, 0);
    let paid = counts(h).await?;
    for (id, word) in (700..).zip(["hail king", "addon", "yes", "helmet", "yes"]) {
        let reply = super::qengine_rewards_fixtures::talk_outcome(owner, a, npc, id, word).await?;
        if word == "helmet" {
            assert!(
                reply.conversation.is_none_or(|c| c.lines.is_empty()),
                "no second helmet quote"
            );
        }
    }
    assert_eq!(counts(h).await?, paid);
    let targets = display_targets(h).await?;
    assert_eq!(targets, ["oteryn:item.tibia.i31510"]);
    let receipts: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_character_quest_receipts WHERE quest_key=$1 AND completes",
    )
    .bind(&base.quest)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(receipts, 1);
    assert_eq!(
        owner
            .root
            .quest_memorial_names(owner.holder, fence, base.quest.clone())
            .await?,
        [name]
    );
    eprintln!("GOLDEN_OUTFITS_POSTGRES verified all three grants and durable completion");
    Ok(())
}
