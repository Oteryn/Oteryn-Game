//! Slice from the Demona gate. The map supplies the gate, the callback and claims
//! supply the reward positions. The left chest grants the emblem and the written parchment together.
use super::classic_quest_native_fixtures::{p, reward, use_object, walk_to};
use super::explorer_brooch_journey_fixtures::{
    Route, assert_progress, cell, claims, relog, rewards, run,
};
use super::l6_paradox_native_fixtures::at;
use super::questpc6_fibula_route_fixtures::level;
use super::{AdmittedSession, ComposedFreshAdmission, TestResult, fixture::Harness};
use oteryn_protocol_oteryn::world_object::UseDisposition::{Committed, Locked, Rejected};
use serde_json::Value;

const BOOK: &str =
    include_str!("../../../../../../content/quests/world-callbacks/crystal-wand.json");

#[derive(serde::Deserialize)]
struct Book<'a> {
    quest: &'a str,
}

#[derive(serde::Deserialize)]
struct Source<'a> {
    #[serde(borrow)]
    callbacks: [Book<'a>; 1],
}

#[test]
fn demona_gate_to_written_parchment_and_both_claims() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let source: Source<'static> = serde_json::from_str(BOOK)?;
    run(
        "crystal-wand-journey",
        Route {
            quest: source.callbacks[0].quest,
            start: cell(32482, 31722, 15),
            spawn: None,
        },
        play,
    )
}

fn definition<'a>(rows: &'a Value, key: &str) -> TestResult<&'a Value> {
    rows["records"]
        .as_array()
        .ok_or("definition shard")?
        .iter()
        .map(|row| &row["definition"])
        .find(|row| row["identity"]["key"] == key)
        .ok_or_else(|| format!("missing definition {key}").into())
}

async fn play(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    mut player: AdmittedSession,
    _: Option<usize>,
) -> TestResult {
    let source: Value = serde_json::from_str(BOOK)?;
    let book = &source["callbacks"][0];
    let quest = book["quest"].as_str().ok_or("book quest")?;
    let quests = serde_json::from_str(include_str!(
        "../../../../../../content/quests/definitions/quests-00000-00099.json"
    ))?;
    let row = definition(&quests, quest)?;
    assert_eq!(row["requirements"]["premium"], false);
    let required: u32 = serde_json::from_value(row["requirements"]["min_level"].clone())?;
    let gate = p(32483, 31722, 15);
    level(
        owner,
        &mut player,
        required.checked_sub(1).ok_or("level gate")?,
    )
    .await?;
    assert_eq!(use_object(owner, &mut player, gate, 1).await?, Locked);
    assert_eq!(at(owner, &player).await?, p(32482, 31722, 15));
    claims(h, &player, &[], 0).await?;
    level(owner, &mut player, required).await?;
    assert_eq!(use_object(owner, &mut player, gate, 1).await?, Committed);
    assert_eq!(at(owner, &player).await?, gate);

    let native = &book["selector"]["native"];
    let pos = serde_json::from_value(native["position"].clone())?;
    let pos_of_throne = pos;
    let ordinal = serde_json::from_value(native["ordinal"].clone())?;
    let track = book["storage"][0]["track"].as_str().ok_or("book track")?;
    assert_progress(owner, h, &player, quest, false, &[(track, None)]).await?;
    walk_to(owner, &mut player, pos, 1).await?;
    assert_eq!(
        use_object(owner, &mut player, pos, ordinal).await?,
        Rejected
    );
    assert_progress(owner, h, &player, quest, false, &[(track, None)]).await?;
    let text = book["effects"]["item_reward"]["text"]
        .as_str()
        .ok_or("letter")?;
    assert!(text.contains("Dear Gelunidas,") && text.ends_with("Ferumbras"));

    let shard = serde_json::from_str(include_str!(
        "../../../../../../content/interactions/reward_claims/reward-claims-00000-00099.json"
    ))?;
    let declared = row["claims"].as_array().ok_or("wand claims")?;
    let items = [
        "oteryn:item.tibia.i2835",
        "oteryn:item.tibia.i3068",
        "oteryn:item.tibia.i2853",
    ];
    assert_eq!(declared.len(), items.len() - 1);
    let mut keys = Vec::new();
    claims(h, &player, &keys, 0).await?;
    for (index, claim) in declared.iter().enumerate() {
        let key = claim["key"].as_str().ok_or("claim key")?;
        let placement = &definition(&shard, key)?["placements"][0];
        let pos = &placement["source_binding"]["project_position"];
        let chest = p(
            serde_json::from_value(pos["x"].clone())?,
            serde_json::from_value(pos["y"].clone())?,
            serde_json::from_value(pos["z"].clone())?,
        );
        walk_to(owner, &mut player, chest, 1).await?;
        reward(owner, &mut player, chest, 1).await?;
        keys.push(key);
        claims(h, &player, &keys, (index + 1).try_into()?).await?;
        assert_progress(
            owner,
            h,
            &player,
            quest,
            index + 1 == declared.len(),
            &[
                (track, None),
                (
                    "oteryn:quest-progress/kv/crystalwand2/claimed",
                    (index == 1).then_some(1),
                ),
            ],
        )
        .await?;
        let inventory = rewards(h, &player).await?;
        assert_eq!(inventory.len(), keys.len());
        for (j, (claim, item, count, _, _)) in inventory.iter().enumerate() {
            assert_eq!(
                (claim.as_str(), item.as_str(), *count),
                (keys[j], items[j + 1], 1)
            );
        }
        if index + 1 == declared.len() {
            assert_eq!(chest.x, 32479);
            assert_letter(h, &player, text).await?;
            let contents: Vec<(String, i64)> = sqlx::query_as(
                "SELECT i.definition_production_key, i.quantity::bigint
                 FROM game_item_nested_entries e JOIN game_item_instances i USING(item_instance_id)
                 WHERE e.parent_item_instance_id=encode($1,'hex')::uuid
                 ORDER BY e.placement_ordinal LIMIT 3",
            )
            .bind(&inventory[index].4)
            .fetch_all(&h.pool)
            .await?;
            assert_eq!(
                contents,
                [("oteryn:item.tibia.i11609".into(), 1), (items[0].into(), 1)]
            );
            let end = at(owner, &player).await?;
            player = relog(owner, h, player, cell(end.x, end.y, -end.floor)).await?;
            assert_eq!(rewards(h, &player).await?, inventory);
            assert_letter(h, &player, text).await?;
            assert_eq!(
                use_object(owner, &mut player, pos_of_throne, ordinal).await?,
                Rejected
            );
            claims(h, &player, &keys, (index + 1).try_into()?).await?;
        }
    }
    Ok(())
}

async fn assert_letter(h: &Harness, player: &AdmittedSession, text: &str) -> TestResult {
    let fence = player.item_fence.ok_or("letter fence")?;
    let letters: Vec<(i64, Option<String>)> = sqlx::query_as(
        "SELECT i.quantity::bigint, t.text
         FROM game_quest_callback_carried(encode($1,'hex')::uuid, encode($2,'hex')::uuid) c
         JOIN game_item_instances i ON i.item_instance_id=c.item
         LEFT JOIN game_item_texts t ON t.item_instance_id=i.item_instance_id
         WHERE i.definition_production_key='oteryn:item.tibia.i2835' LIMIT 2",
    )
    .bind(fence.character_id.as_bytes().as_slice())
    .bind(player.world_id.as_bytes().as_slice())
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(letters, [(1, Some(text.to_owned()))]);
    Ok(())
}
