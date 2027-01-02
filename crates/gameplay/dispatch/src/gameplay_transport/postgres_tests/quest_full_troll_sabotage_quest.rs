//! Fandom Troll Sabotage Quest/Spoiler, both rewards. Prepare Premium, the
//! two worn travel items and positions between sites. All progress is earned.
use super::{
    TestResult,
    classic_quests_fixtures::{install_positions, talk},
    fixture::{debug, id},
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
    let result = walk_premium(NAME, place, |w| Box::pin(journey(w, false)))
        .and_then(|()| walk_premium(NAME, place, |w| Box::pin(journey(w, true))));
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
    // The stairs are east of the run-up. There is no tile south of it.
    approach.x += 1;
    let timer = &run.operations().next().ok_or("jump timer")?.track;
    assert!(w.track(timer).await?.is_none());
    // The donor compares whole wall-clock seconds, so the run-up window is one
    // to two seconds long. Start on a fresh second, as three paced steps last
    // about 1.3 seconds. A slow runner can still miss the window. Only then is
    // the whole run-up repeated: a jump refused inside one second is a failure.
    for attempt in 1.. {
        w.stand(approach).await?;
        let part = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .subsec_millis();
        tokio::time::sleep(std::time::Duration::from_millis((1_000 - part).into())).await;
        let started = Instant::now();
        w.step(West).await?;
        assert!(w.is_at(trigger(run)?).await?);
        for _ in trigger(leap)?.y..trigger(run)?.y {
            w.step(North).await?;
        }
        let elapsed = started.elapsed();
        assert!(w.track(timer).await?.is_some_and(|v| v > 0));
        if w.is_at(landing(leap)?).await? {
            break;
        }
        assert!(
            attempt < 10 && elapsed > std::time::Duration::from_secs(1),
            "timed jump, attempt {attempt}, run-up {elapsed:?}"
        );
    }
    assert_eq!(
        landing(leap)?,
        TilePos {
            y: trigger(back)?.y - 1,
            ..trigger(back)?
        }
    );
    Ok(())
}

async fn lose_necklace(w: &mut Walk<'_, '_, '_, '_>, home: TilePos) -> TestResult {
    use crate::gameplay_transport::{
        capabilities::SelectedCapabilities, connection::FreshAdmissionAuthority,
    };
    use oteryn_protocol_oteryn::item_view::{
        CAPABILITY_ITEM_STACK_COUNT_V1, ItemMoveOutcome, WorldTilePosition,
    };
    w.admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        w.owner.offered_capabilities(),
        &[4, 6, 11, 12, 14, 15, 18, CAPABILITY_ITEM_STACK_COUNT_V1],
    )
    .ok_or("necklace drop capabilities")?;
    let necklace = w
        .owner
        .active_generation
        .and_then(|generation| generation.native_gameplay())
        .and_then(|native| native.item_index())
        .and_then(|index| index.definition_ref("Item", "oteryn:item.tibia.i7754", "definition-r1"))
        .ok_or("necklace binding")?;
    let (next, outcome, _) = super::map_seed_planting_fixtures::drop_exchange_at(
        w.owner,
        *w.admitted,
        w.admitted.continuity.next_command_id,
        None,
        necklace,
        1,
        false,
        WorldTilePosition {
            x: home.x.into(),
            y: home.y.into(),
            floor: -i16::from(home.floor),
        },
    )
    .await?;
    *w.admitted = next;
    assert_eq!(outcome, Some(ItemMoveOutcome::Moved));
    assert!(rewards(w).await?.is_empty());
    Ok(())
}

async fn platinum(w: &Walk<'_, '_, '_, '_>) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT COALESCE(sum(i.quantity),0)::bigint
        FROM game_quest_callback_carried(encode($1,'hex')::uuid,encode($2,'hex')::uuid) c
        JOIN game_item_instances i ON i.item_instance_id=c.item
        WHERE i.lifecycle=1 AND i.definition_production_key='oteryn:item.tibia.i3035'",
    )
    .bind(id(41).as_slice())
    .bind(id(42).as_slice())
    .fetch_one(&w.h.pool)
    .await?)
}

async fn journey(w: &mut Walk<'_, '_, '_, '_>, lost: bool) -> TestResult {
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
    home.x += 1;
    w.stand(home).await?;
    let before = platinum(w).await?;
    let reply = if lost {
        lose_necklace(w, home).await?;
        let fallback: Value = serde_json::from_str(include_str!(
            "../../../../../../content/quests/npc-callbacks/r4_troll_sabotage.json"
        ))?;
        fallback["callbacks"][0]["reply"].clone()
    } else {
        rules[4]["reply"].clone()
    };
    talk(w.owner, w.admitted, jerom, 1220, "hi").await?;
    for command in [1221, 1222] {
        let lines = talk(w.owner, w.admitted, jerom, command, "mission").await?;
        assert_eq!(serde_json::to_value(lines)? == reply, command == 1221);
        assert_eq!(w.track(track).await?, Some(3));
        if lost {
            assert!(rewards(w).await?.is_empty());
            assert_eq!(platinum(w).await? - before, 2);
        } else {
            assert_eq!(
                rewards(w).await?,
                vec![("oteryn:item.tibia.i646".into(), 1)]
            );
            assert_eq!(platinum(w).await?, before);
        }
    }
    let done:bool = sqlx::query_scalar("SELECT completed_character_revision IS NOT NULL FROM game_character_quest_states WHERE character_id=encode($1,'hex')::uuid AND quest_key=$2")
        .bind(id(41).as_slice()).bind(quest).fetch_one(&w.h.pool).await?;
    assert!(done);
    let fence = w
        .owner
        .current_quest_fence(w.admitted.game_session_id)
        .await
        .map_err(|()| "journal fence")?
        .ok_or("journal fence")?;
    let saved = w
        .owner
        .root
        .read_character_quest_state(w.owner.character, fence.character_id)
        .await
        .map_err(debug)?;
    let state = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
        .map_err(debug)?;
    let log = oteryn_gameplay_quests::quest::log::loader::load_embedded_quest_log(&state)?.content;
    let index = log
        .active()
        .quests()
        .iter()
        .position(|q| q.key == "oteryn:quest.tibia_tales.troll_sabotage")
        .ok_or("Tibia Tales journal")?;
    let line = log
        .line(&saved, index.try_into()?)
        .ok_or("visible journal")?;
    assert!(line.completed);
    assert!(
        matches!(line.missions.as_slice(), [m] if m.done && m.text.contains("still waiting for a troll lady"))
    );
    eprintln!("PG_EXECUTED {quest} stages 1,2,3 and reward replay");
    Ok(())
}
