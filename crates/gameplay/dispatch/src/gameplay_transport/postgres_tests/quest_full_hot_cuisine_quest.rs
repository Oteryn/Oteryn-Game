//! One fresh Premium apprentice. Only level, travel, purchased ingredients and spare
//! backpacks are prepared. All progress comes from Jean Pierre and upstairs USEs.
use super::fixture::debug;
use super::{
    TestResult,
    classic_quests_fixtures::{install_positions, talk},
    source_map_walk_fixtures::{Place, Walk, tile},
};
use crate::durability::quest_state::npc_program::{self, NpcEligibility, NpcProgramRequest};
use crate::foundation::{CommandId, CommandRef};
use crate::map::overlay::TilePos;
use oteryn_gameplay_quests::quest::npc_rules::NpcRuleTrigger;
use oteryn_gameplay_quests::quest::{
    hot_cuisine::{EMBEDDED, NPC, QUEST},
    world_callbacks::Position,
};
use oteryn_protocol_oteryn::{world_object::UseDisposition, world_spatial::StepDirection};
use serde_json::Value;
use std::time::Instant;

fn chef() -> TestResult<TilePos> {
    let placements: Value = serde_json::from_str(include_str!(
        "../../../../../../content/world/npc-placements/placements-00500-00999.json"
    ))?;
    let row = placements["records"]
        .as_array()
        .ok_or("placements")?
        .iter()
        .find(|r| r["declaration"]["npc"] == NPC)
        .ok_or("Jean Pierre")?;
    let cell = &row["declaration"]["cell"];
    Ok(tile(
        serde_json::from_value(cell["x"].clone())?,
        serde_json::from_value(cell["y"].clone())?,
        -serde_json::from_value::<i8>(cell["floor"].clone())?,
    ))
}

fn chests() -> TestResult<Vec<Value>> {
    let data: Value = serde_json::from_str(include_str!(
        "../../../../../../content/quests/world-callbacks/hot-cuisine-books.json"
    ))?;
    Ok(data["callbacks"].as_array().ok_or("books")?.clone())
}

fn chest(row: &Value) -> TestResult<TilePos> {
    let p: Position = serde_json::from_value(row["selector"]["position"].clone())?;
    Ok(tile(p.x, p.y, p.floor))
}

#[test]
fn apprentice_to_culinary_master() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let started = Instant::now();
    let npc = chef()?;
    let books = chests()?;
    let north = chest(&books[1])?;
    let south = chest(&books[0])?;
    let place = Place {
        from: tile(north.x, north.y, npc.floor),
        to: tile(npc.x + 1, south.y, north.floor),
        start: tile(npc.x + 1, npc.y, npc.floor),
    };
    let result =
        super::source_map_walk_fixtures::walk_premium("hot-cuisine", place, |w| Box::pin(play(w)));
    eprintln!(
        "POSTGRES_CASE_COMPLETED {QUEST} duration={:?} success={}",
        started.elapsed(),
        result.is_ok()
    );
    result
}

fn key(value: &Value) -> TestResult<&str> {
    value.as_str().ok_or_else(|| "content key".into())
}

async fn quantity(w: &Walk<'_, '_, '_, '_>, item: &str) -> TestResult<i64> {
    Ok(sqlx::query_scalar("SELECT coalesce(sum(quantity),0)::bigint FROM game_item_instances WHERE lifecycle=1 AND definition_production_key=$1").bind(item).fetch_one(&w.h.pool).await?)
}

async fn carried(w: &Walk<'_, '_, '_, '_>, item: &str) -> TestResult<Vec<u8>> {
    Ok(sqlx::query_scalar(
        "SELECT uuid_send(i.item_instance_id) FROM game_item_container_entries e
        JOIN game_item_instances i USING(item_instance_id) WHERE i.definition_production_key=$1
        ORDER BY e.placement_ordinal DESC LIMIT 1",
    )
    .bind(item)
    .fetch_one(&w.h.pool)
    .await?)
}

async fn ingredients(
    w: &Walk<'_, '_, '_, '_>,
    recipe: &Value,
    p: TilePos,
    n: &mut u64,
) -> TestResult {
    for input in recipe["ingredients"].as_array().ok_or("ingredients")? {
        let item = key(&input["item"])?;
        let count = serde_json::from_value::<u16>(input["count"].clone())?;
        let fluid = input["subtype"].as_i64();
        let units = if fluid.is_some() { 1 } else { count };
        for _ in 0..count / units {
            *n += 1;
            super::classic_quest_parity_fixtures::supply(
                w.owner,
                w.admitted,
                item,
                Position {
                    x: p.x + 1,
                    y: p.y,
                    floor: p.floor,
                },
                *n,
                units,
            )
            .await?;
        }
        if let Some(subtype) = fluid {
            // As in what_a_foolish_journey, only fill the purchased empty vials.
            let mut tx = w.h.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role=replica")
                .execute(&mut *tx)
                .await?;
            let filled=sqlx::query("INSERT INTO game_item_fluid_states(item_instance_id,world_id,fluid_subtype,last_transaction_id)
              SELECT i.item_instance_id,i.world_id,$2,game_character_uuid_v7() FROM game_item_instances i
              WHERE i.lifecycle=1 AND i.definition_production_key=$1 AND NOT EXISTS
              (SELECT 1 FROM game_item_fluid_states f WHERE f.item_instance_id=i.item_instance_id)")
                .bind(item).bind(i16::try_from(subtype)?).execute(&mut *tx).await?;
            assert_eq!(filled.rows_affected(), u64::from(count));
            tx.commit().await?;
        }
        assert_eq!(quantity(w, item).await?, i64::from(count), "{item}");
    }
    Ok(())
}

async fn play(w: &mut Walk<'_, '_, '_, '_>) -> TestResult {
    let facts: Value = serde_json::from_str(include_str!(
        "../../../../../../content/quests/native-facts/hot-cuisine.json"
    ))?;
    let menu: Value = serde_json::from_str(EMBEDDED)?;
    let recipes = menu["recipes"].as_array().ok_or("recipes")?;
    let dialogue: Value = serde_json::from_str(include_str!(
        "../../../../../../content/dialogues/quest-rules/quest-batch3-a-hot_cuisine.json"
    ))?;
    let rules = dialogue["rules"].as_array().ok_or("rules")?;
    let dish = |recipe: &Value| -> TestResult<&str> {
        let rule = rules
            .iter()
            .find(|r| {
                r["effects"].as_array().is_some_and(|effects| {
                    effects
                        .iter()
                        .any(|e| e["kind"] == "set_topic" && e["value"] == recipe["topic"])
                })
            })
            .ok_or("dish choice")?;
        key(&rule["keywords"][0])
    };
    let stage = key(&menu["quest_start_track"])?;
    let current = key(&menu["current_dish_track"])?;
    let log = key(&menu["quest_log_track"])?;
    let door = key(&menu["cookbook_door_track"])?;
    let level = serde_json::from_value(facts["level"].clone())?;
    super::questpc6_fibula_route_fixtures::level(w.owner, w.admitted, level).await?;
    let p = chef()?;
    let [jean] = install_positions(
        w.owner,
        w.admitted,
        [NPC],
        [Position {
            x: p.x,
            y: p.y,
            floor: p.floor,
        }],
    )
    .await?;
    let mut commands = 50000..;
    macro_rules! say {
        ($word:expr) => {
            talk(
                w.owner,
                w.admitted,
                jean,
                commands.next().ok_or("command")?,
                $word,
            )
            .await?
        };
    }
    assert_eq!(w.track(stage).await?, None);
    // The dispatch clock is live. Also exercise the production August branch
    // deterministically, without changing the clock used for durable cooking.
    let august = rules
        .iter()
        .find(|r| r["trigger"] == "greet" && !r["reply"][0].is_null())
        .ok_or("event greeting")?;
    let event_month: i32 = serde_json::from_value(
        august["guards"]
            .as_array()
            .ok_or("greeting guards")?
            .iter()
            .find(|g| g["kind"] == "calendar_month")
            .ok_or("event month")?["value"]
            .clone(),
    )?;
    let event_time: i64 = sqlx::query_scalar(
        "SELECT extract(epoch FROM make_date(extract(year FROM now())::int,$1,1))::bigint",
    )
    .bind(event_month)
    .fetch_one(&w.h.pool)
    .await?;
    let greeting_plan = npc_program::preview(
        &NpcProgramRequest {
            command: CommandRef::new(
                w.admitted.game_session_id,
                CommandId::new(49999).map_err(debug)?,
            ),
            npc: NPC.into(),
            trigger: NpcRuleTrigger::Greet,
            message: "hi".into(),
            topic: 0,
            transition_key: String::new(),
        },
        &Default::default(),
        w.owner.quest_catalogue.as_deref().ok_or("catalogue")?,
        event_time,
        &NpcEligibility {
            level,
            premium_current: true,
            ..Default::default()
        },
    )
    .map_err(debug)?
    .ok_or("August greeting")?;
    assert_eq!(serde_json::to_value(&greeting_plan.reply)?, august["reply"]);
    // Settle Premium delivery before the dialogue reads its in-memory view.
    let session = w.admitted.game_session_id;
    assert!(
        w.owner
            .session_premium_gate(session)
            .await
            .premium_current()
    );
    let greeting = say!("hi");
    let month: i32 = sqlx::query_scalar("SELECT extract(month FROM now() AT TIME ZONE 'UTC')::int")
        .fetch_one(&w.h.pool)
        .await?;
    let speaker = w
        .owner
        .states
        .chat
        .speaker_name(session)
        .ok_or("chef's guest")?;
    let expected = greeting_plan
        .reply
        .iter()
        .map(|line| oteryn_gameplay_npc::quest_greetings::render_player_name(line, &speaker))
        .collect::<Vec<_>>();
    assert_eq!(greeting == expected, month == event_month);
    for word in ["cook", "recipes", "apprentice", "yes"] {
        assert!(!say!(word).is_empty(), "{word}");
    }
    for k in [stage, current, log] {
        assert_eq!(w.track(k).await?, Some(1), "{k}");
    }
    // Leave the first timestamp absent. Exercise both persisted unset values
    // on subsequent confirmations without granting any dish or quest progress.
    assert_eq!(w.track(key(&recipes[0]["last_track"])?).await?, None);
    for (recipe, unset) in recipes[1..3].iter().zip([-1_i64, 0]) {
        let track = key(&recipe["last_track"])?;
        // Imported defaults predate local receipts. Restore only this fixture
        // row in isolation, with normal receipt checks for every command.
        let mut tx = w.h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        let seeded = sqlx::query(
            "INSERT INTO game_character_quest_tracks
                (character_id, track_key, quest_key, value, committed_character_revision)
             SELECT character_id, $1, quest_key, $2, committed_character_revision
             FROM game_character_quest_tracks WHERE track_key=$3 AND quest_key=$4",
        )
        .bind(track)
        .bind(unset)
        .bind(stage)
        .bind(QUEST)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        assert_eq!(seeded.rows_affected(), 1);
        assert_eq!(w.track(track).await?, Some(unset));
    }
    let last = recipes.last().ok_or("last recipe")?;
    assert!(
        say!(dish(last)?).is_empty(),
        "can't skip straight to Zaoan Sauce"
    );
    assert_eq!(w.track(current).await?, Some(1));
    let mut n = 2000;
    let mut unlocked = false;
    for round in 1..=2 {
        w.give("oteryn:item.tibia.i2854", tile(p.x + 1, p.y, p.floor))
            .await?;
        let bag = carried(w, "oteryn:item.tibia.i2854").await?;
        let bag = bag.try_into().map_err(|_| "bag UUID")?;
        for recipe in recipes {
            let word = dish(recipe)?;
            eprintln!("round {round} {word}");
            if round == 1 {
                assert_eq!(w.track(current).await?, recipe["index"].as_i64());
                assert!(!say!("recipe").is_empty(), "{word}");
            }
            let reward = key(&recipe["reward"]["item"])?;
            ingredients(w, recipe, p, &mut n).await?;
            assert!(!say!(word).is_empty(), "{word}");
            assert_eq!(w.track(current).await?, recipe["index"].as_i64());
            let reply = say!("yes");
            assert_eq!(serde_json::to_value(reply)?, recipe["reply"], "{word}");
            for input in recipe["ingredients"].as_array().ok_or("ingredients")? {
                assert_eq!(quantity(w, key(&input["item"])?).await?, 0, "{word}");
            }
            assert_eq!(
                quantity(w, reward).await?,
                round * recipe["reward"]["count"].as_i64().ok_or("reward count")?
            );
            assert_eq!(
                w.track(key(&recipe["cook_count_track"])?).await?,
                Some(round)
            );
            assert_eq!(w.track(current).await?, recipe["next_dish"].as_i64());
            assert_eq!(
                w.track(log).await?,
                if round == 1 {
                    recipe["quest_log"].as_i64()
                } else {
                    last["quest_log"].as_i64()
                }
            );
            let complete = round == 2 || recipe["completes_menu"] == true;
            assert_eq!(w.track(stage).await?, Some(if complete { 2 } else { 1 }));
            unlocked |= recipe["opens_cookbook_door"] == true;
            assert_eq!(w.track(door).await?, unlocked.then_some(1));
            if round == 2 {
                assert_eq!(w.track(key(&recipe["bonus_used_track"])?).await?, Some(1));
            }
            let awards:i64=sqlx::query_scalar("SELECT count(*) FROM game_account_achievements WHERE achievement_key='oteryn:achievement/culinary_master'").fetch_one(&w.h.pool).await?;
            assert_eq!(awards, i64::from(round == 2 && recipe == last));
            let item = carried(w, reward).await?;
            super::corpse_loot_fixtures::into_bag(
                w.owner,
                w.admitted,
                item.try_into().map_err(|_| "dish UUID")?,
                bag,
                commands.next().ok_or("move")?,
            )
            .await?;
        }
        let completions: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_character_quest_receipts WHERE quest_key=$1 AND completes",
        )
        .bind(QUEST)
        .fetch_one(&w.h.pool)
        .await?;
        assert_eq!(completions, 1);
    }
    assert!(!say!(dish(last)?).is_empty());
    assert_eq!(
        serde_json::to_value(say!("yes"))?,
        menu["already_cooked_reply"]
    );
    assert_eq!(quantity(w, key(&last["reward"]["item"])?).await?, 2);
    w.owner
        .refresh_quest_session(w.admitted.game_session_id, false)
        .await;
    for row in chests()? {
        let at = chest(&row)?;
        w.stand(tile(at.x + 2, at.y, at.floor)).await?;
        w.pass(2)?;
        assert_eq!(
            w.use_object(tile(at.x + 1, at.y, at.floor), 1).await?,
            UseDisposition::Committed
        );
        w.step(StepDirection::West).await?;
        assert_eq!(w.use_object(at, 1).await?, UseDisposition::Committed);
        assert_ne!(w.use_object(at, 1).await?, UseDisposition::Committed);
        let item = key(&row["item_reward"]["item"])?;
        assert_eq!(quantity(w, item).await?, 1);
        let text:String=sqlx::query_scalar("SELECT t.text FROM game_item_texts t JOIN game_item_instances i USING(item_instance_id) WHERE i.definition_production_key=$1").bind(item).fetch_one(&w.h.pool).await?;
        assert_eq!(text, key(&row["item_reward"]["text"])?);
    }
    Ok(())
}
