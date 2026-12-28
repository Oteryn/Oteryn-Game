//! Fandom Troll Sabotage Quest/Spoiler, necklace route. Prepare Premium, the
//! two worn travel items and positions between sites. All progress is earned.
use super::{
    TestResult,
    classic_quests_fixtures::{install_positions, talk},
    fixture::id,
    source_map_walk_fixtures::{Place, Walk, tile, walk_premium},
};
use crate::map::overlay::TilePos;
use oteryn_gameplay_quests::quest::world_callbacks::{self, Callback, Position};
use oteryn_protocol_oteryn::world_spatial::StepDirection::{North, South, West};
use serde_json::Value;
use std::time::Instant;

const NAME: &str = "troll_sabotage_full_journey";
const RULES: &str = include_str!(
    "../../../../../../content/dialogues/quest-rules/quest-batch3-c-troll_sabotage_quest.json"
);

fn placement(rows: &str, npc: &str) -> TestResult<Position> {
    let data: Value = serde_json::from_str(rows)?;
    let row = data["records"]
        .as_array()
        .ok_or("placements")?
        .iter()
        .map(|r| &r["declaration"])
        .find(|r| r["npc"] == npc)
        .ok_or("NPC placement")?;
    let mut at: Position = serde_json::from_value(row["cell"].clone())?;
    at.floor = -at.floor;
    Ok(at)
}

fn cell(p: Position) -> TilePos {
    tile(p.x, p.y, p.floor)
}

fn trigger(c: &Callback) -> TestResult<TilePos> {
    Ok(cell(
        c.selector.native.as_ref().ok_or("native step")?.position,
    ))
}

fn landing(c: &Callback) -> TestResult<TilePos> {
    Ok(cell(c.teleport.ok_or("landing")?))
}

fn npc_sites(rules: &Value) -> TestResult<[Position; 2]> {
    Ok([
        placement(
            include_str!(
                "../../../../../../content/world/npc-placements/placements-00500-00999.json"
            ),
            rules["rules"][4]["npc"].as_str().ok_or("Jerom")?,
        )?,
        placement(
            include_str!(
                "../../../../../../content/world/npc-placements/placements-00000-00055.json"
            ),
            rules["rules"][0]["npc"].as_str().ok_or("Chief")?,
        )?,
    ])
}

#[test]
fn troll_sabotage_full_journey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let rules: Value = serde_json::from_str(RULES)?;
    let sites = npc_sites(&rules)?;
    let mut entrance = cell(sites[0]);
    entrance.x += 1;
    let mut place = Place {
        from: entrance,
        to: entrance,
        start: entrance,
    };
    for p in sites.into_iter().map(cell).chain(
        world_callbacks::load()?
            .iter()
            .filter(|c| c.quest == rules["quest"])
            .flat_map(|c| [c.selector.native.as_ref().map(|s| s.position), c.teleport])
            .flatten()
            .map(cell),
    ) {
        place.from.x = place.from.x.min(p.x);
        place.from.y = place.from.y.min(p.y);
        place.from.floor = place.from.floor.min(p.floor);
        place.to.x = place.to.x.max(p.x);
        place.to.y = place.to.y.max(p.y);
        place.to.floor = place.to.floor.max(p.floor);
    }
    let result = walk_premium(NAME, place, |w| Box::pin(journey(w)));
    eprintln!(
        "POSTGRES_CASE_COMPLETED {NAME} duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

async fn equip(w: &Walk<'_, '_, '_, '_>, slot: i16, item: &str, instance: u8) -> TestResult {
    let mut tx = w.h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Item',$3,'definition-r1',1,1,encode($1,'hex')::uuid)")
        .bind(id(instance).as_slice()).bind(id(42).as_slice()).bind(item).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_character_equipment_slots(character_id,world_id,slot,item_instance_id,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,encode($4,'hex')::uuid,encode($4,'hex')::uuid)")
        .bind(id(41).as_slice()).bind(id(42).as_slice()).bind(slot).bind(id(instance).as_slice()).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}

async fn rewards(w: &Walk<'_, '_, '_, '_>) -> TestResult<Vec<(String, i64)>> {
    Ok(sqlx::query_as("SELECT i.definition_production_key, i.quantity::bigint
        FROM game_quest_callback_carried(encode($1,'hex')::uuid,encode($2,'hex')::uuid) c
        JOIN game_item_instances i ON i.item_instance_id=c.item
        WHERE i.lifecycle=1 AND i.definition_production_key IN ('oteryn:item.tibia.i646','oteryn:item.tibia.i7754')")
        .bind(id(41).as_slice()).bind(id(42).as_slice()).fetch_all(&w.h.pool).await?)
}

async fn mountain(w: &mut Walk<'_, '_, '_, '_>, quest: &str) -> TestResult {
    let callbacks = world_callbacks::load()?;
    let find = |suffix: &str| {
        callbacks
            .iter()
            .find(|c| c.quest == quest && c.key.ends_with(suffix))
            .ok_or("mountain callback")
    };
    let dive = find("/dive-north")?;
    let deep = find("/dive-deeper")?;
    let run = find("/jump-run-up")?;
    let leap = find("/jump-north")?;
    let back = find("/jump-south")?;
    let mut river = trigger(dive)?;
    river.x += 1;
    w.stand(river).await?;
    w.step(West).await?;
    assert!(w.is_at(river).await?, "bareheaded dive refused");
    equip(w, 1, "oteryn:item.tibia.i5460", 112).await?;
    w.step(West).await?;
    assert!(w.is_at(landing(dive)?).await?, "river dive");
    let mut vortex = trigger(deep)?;
    vortex.x += 1;
    w.stand(vortex).await?;
    w.step(West).await?;
    assert!(w.is_at(landing(deep)?).await?, "vortex");
    equip(w, 4, "oteryn:item.tibia.i3079", 113).await?;
    let mut approach = trigger(run)?;
    approach.y += 1;
    w.stand(approach).await?;
    let timer = &run.operations().next().ok_or("jump timer")?.track;
    assert!(w.track(timer).await?.is_none());
    w.step(North).await?;
    assert!(w.is_at(trigger(run)?).await?);
    assert!(w.track(timer).await?.is_some_and(|v| v > 0));
    for _ in trigger(leap)?.y..trigger(run)?.y {
        w.step(North).await?;
    }
    assert!(w.is_at(landing(leap)?).await?, "timed jump");
    assert_eq!(
        landing(leap)?,
        TilePos {
            y: trigger(back)?.y - 1,
            ..trigger(back)?
        }
    );
    Ok(())
}

async fn journey(w: &mut Walk<'_, '_, '_, '_>) -> TestResult {
    let doc: Value = serde_json::from_str(RULES)?;
    let quest = doc["quest"].as_str().ok_or("quest")?;
    let track = doc["tracks"][0]["key"].as_str().ok_or("questline")?;
    let rules = &doc["rules"];
    let sites = npc_sites(&doc)?;
    let [jerom, chief] = install_positions(
        w.owner,
        w.admitted,
        [
            rules[4]["npc"].as_str().ok_or("Jerom")?,
            rules[0]["npc"].as_str().ok_or("Chief")?,
        ],
        sites,
    )
    .await?;
    talk(w.owner, w.admitted, jerom, 1200, "hi").await?;
    talk(w.owner, w.admitted, jerom, 1201, "yes").await?;
    assert!(w.track(track).await?.is_none());
    assert_eq!(
        talk(w.owner, w.admitted, jerom, 1202, "mission")
            .await?
            .len(),
        3
    );
    talk(w.owner, w.admitted, jerom, 1203, "yes").await?;
    assert_eq!(w.track(track).await?, Some(1));
    talk(w.owner, w.admitted, jerom, 1204, "bye").await?;
    mountain(w, quest).await?;
    let mut at = cell(sites[1]);
    at.y += 1;
    w.stand(at).await?;
    talk(w.owner, w.admitted, chief, 1210, "hi").await?;
    for (i, word) in ["kill", "lady", "yes", "Walker"].into_iter().enumerate() {
        assert_eq!(w.track(track).await?, Some(1));
        let lines = talk(w.owner, w.admitted, chief, 1211 + u64::try_from(i)?, word).await?;
        assert_eq!(serde_json::to_value(lines)?, rules[i]["reply"]);
    }
    assert_eq!(w.track(track).await?, Some(2));
    assert_eq!(
        rewards(w).await?,
        vec![("oteryn:item.tibia.i7754".into(), 1)]
    );
    talk(w.owner, w.admitted, chief, 1215, "bye").await?;
    let callbacks = world_callbacks::load()?;
    let back = callbacks
        .iter()
        .find(|c| c.quest == quest && c.key.ends_with("/jump-south"))
        .ok_or("return")?;
    let mut edge = trigger(back)?;
    edge.y -= 1;
    w.stand(edge).await?;
    w.step(South).await?;
    assert!(w.is_at(landing(back)?).await?);
    let mut home = cell(sites[0]);
    home.y += 1;
    w.stand(home).await?;
    talk(w.owner, w.admitted, jerom, 1220, "hi").await?;
    for command in [1221, 1222] {
        let lines = talk(w.owner, w.admitted, jerom, command, "mission").await?;
        assert_eq!(
            serde_json::to_value(lines)? == rules[4]["reply"],
            command == 1221
        );
        assert_eq!(w.track(track).await?, Some(3));
        assert_eq!(
            rewards(w).await?,
            vec![("oteryn:item.tibia.i646".into(), 1)]
        );
    }
    let done:bool = sqlx::query_scalar("SELECT completed_character_revision IS NOT NULL FROM game_character_quest_states WHERE character_id=encode($1,'hex')::uuid AND quest_key=$2")
        .bind(id(41).as_slice()).bind(quest).fetch_one(&w.h.pool).await?;
    assert!(done);
    eprintln!("PG_EXECUTED {quest} stages 1,2,3 and reward replay");
    Ok(())
}
