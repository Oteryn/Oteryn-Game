//! Prepare a free character at the Demona gate after the shared Maze approach.
//! Award XP for the two gate attempts. All travel after that is by player commands.
use super::classic_quest_native_fixtures::{p, walk_to};
use super::explorer_brooch_journey_fixtures::{
    Route, assert_at, cell, chest, claims, hidden_log, relog, rewards, run, use_expect,
};
use super::l6_paradox_native_fixtures::at;
use super::questpc6_fibula_route_fixtures::level;
use super::questpc8_authored_programmes_fixtures::object_target;
use super::{AdmittedSession, ComposedFreshAdmission, TestResult, fixture::Harness};
use crate::map::overlay::TilePos;
use oteryn_protocol_oteryn::world_object::UseDisposition::{Committed, Locked, NothingToUse};
use serde_json::Value;

// The shared Demona entrance, as in demona_ring_journey.
const GATE: TilePos = cell(32483, 31722, 15);
const START: TilePos = TilePos {
    x: GATE.x - 1,
    ..GATE
};

fn definition() -> TestResult<&'static Value> {
    static SHARD: std::sync::OnceLock<Value> = std::sync::OnceLock::new();
    if SHARD.get().is_none() {
        let shard = serde_json::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../content/quests/definitions/quests-00000-00099.json"
        )))?;
        SHARD.get_or_init(|| shard);
    }
    SHARD.get().ok_or("quest shard")?["records"]
        .as_array()
        .ok_or("quest records")?
        .iter()
        .map(|row| &row["definition"])
        .find(|row| row["display_name"] == "Purple Tome Quest")
        .ok_or_else(|| "Purple Tome definition".into())
}

#[test]
fn purple_tome_full_journey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let quest = definition()?["identity"]["key"]
        .as_str()
        .ok_or("quest key")?;
    // This selector loads the pinned Demona sectors from the gate to the library.
    // The fixture runs only the play function supplied here.
    run(
        "crystal-wand-journey",
        Route {
            quest,
            start: START,
            spawn: None,
        },
        play,
    )
}

async fn play(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    mut player: AdmittedSession,
    index: Option<usize>,
) -> TestResult {
    let quest = definition()?;
    assert_eq!(quest["kind"], "reward_only");
    assert_eq!(quest["shown_in_quest_log"], false);
    assert_eq!(quest["requirements"]["premium"], false);
    let required = u32::try_from(quest["requirements"]["min_level"].as_u64().ok_or("level")?)?;
    assert_eq!(required, 60);
    let keys = quest["claims"]
        .as_array()
        .ok_or("claims")?
        .iter()
        .map(|row| row["key"].as_str().ok_or("claim key"))
        .collect::<Result<Vec<_>, _>>()?;
    // Crystal 201189f8 data-global/startup/tables/chest.lua:1571-1591.
    let books = [(6128, 2822), (6129, 2823), (6130, 2848)];
    assert_eq!(keys.len(), books.len());
    let cases = super::quest_catalogue_chests_fixtures::cases()?;
    level(owner, &mut player, required - 1).await?;
    let gate = object_target(owner, GATE, 1)?;
    use_expect(owner, &mut player, &gate, Locked).await?;
    assert_at(owner, &player, START).await?;
    claims(h, &player, &[], 0).await?;
    assert!(rewards(h, &player).await?.is_empty());
    level(owner, &mut player, required).await?;
    use_expect(owner, &mut player, &gate, Committed).await?;
    assert_at(owner, &player, GATE).await?;
    hidden_log(owner, &mut player, index).await?;

    let mut inventory = Vec::new();
    for (i, (uid, item)) in books.into_iter().enumerate() {
        let case = cases
            .iter()
            .find(|case| case.claim == keys[i] && case.unique == uid && case.servable)
            .ok_or("missing Demona bookcase")?;
        let (x, y, floor) = case.position;
        walk_to(owner, &mut player, p(x, y, -floor), 1).await?;
        let target = chest(owner, keys[i])?;
        use_expect(owner, &mut player, &target, Committed).await?;
        claims(h, &player, &keys[..=i], 0).await?;
        let after = rewards(h, &player).await?;
        assert_eq!(after.len(), i + 1);
        assert_eq!(&after[..i], inventory.as_slice());
        let (claim, root, quantity, key, _) = &after[i];
        assert_eq!(claim, keys[i]);
        assert_eq!(root, &format!("oteryn:item.tibia.i{item}"));
        assert_eq!((*quantity, *key), (1, None));
        if i < 2 {
            let [(carrier, body)] = case.texts.as_slice() else {
                return Err("missing map inscription".into());
            };
            assert_eq!(carrier, root);
            assert!(
                oteryn_gameplay_dispatch_items::gameplay_transport::item_look::is_readable_document(
                    owner.active_generation,
                    &crate::durability::item_mint::TypedDefinitionRef {
                        family: "Item".into(),
                        production_key: root.clone(),
                        revision_ref: "definition-r1".into(),
                    }
                )
            );
            assert_map(h, &after[i].4, body).await?;
        }
        inventory = after;
        use_expect(owner, &mut player, &target, NothingToUse).await?;
        assert_eq!(rewards(h, &player).await?, inventory);
    }

    let end = at(owner, &player).await?;
    let mut player = relog(owner, h, player, cell(end.x, end.y, -end.floor)).await?;
    hidden_log(owner, &mut player, index).await?;
    let tome = chest(owner, keys[2])?;
    use_expect(owner, &mut player, &tome, NothingToUse).await?;
    claims(h, &player, &keys, 0).await?;
    assert_eq!(rewards(h, &player).await?, inventory);
    for (claim, _, _, _, id) in inventory.iter().take(2) {
        let case = cases
            .iter()
            .find(|row| &row.claim == claim)
            .ok_or("map case")?;
        assert_map(h, id, &case.texts[0].1).await?;
    }
    Ok(())
}

async fn assert_map(h: &Harness, id: &[u8], expected: &str) -> TestResult {
    let text: String = sqlx::query_scalar(
        "SELECT t.text FROM game_item_texts t
        JOIN game_reward_claim_mint_receipts r USING(item_instance_id)
        WHERE t.item_instance_id=encode($1,'hex')::uuid AND t.text=r.root_text
        AND t.text_revision=1 AND t.writer_character_id IS NULL",
    )
    .bind(id)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(text, expected);
    Ok(())
}
