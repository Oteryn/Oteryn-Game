//! Target, ordinal, tool and progress come from the named content/quests callbacks.
//! Each start is an adjacent tile (the north bank for the lake) in content/world/placements.
use super::TestResult;
use super::qengine_voucher_stories_fixtures::quantity;
use super::source_map_walk_fixtures::{Place, Walk, tile, walk};
use crate::map::overlay::TilePos;
use oteryn_protocol_oteryn::world_object::UseDisposition::{Committed, NothingToUse, Rejected};

fn around(at: TilePos, start: TilePos) -> Place {
    Place {
        from: tile(at.x - 3, at.y - 3, at.floor),
        to: tile(at.x + 3, at.y + 3, at.floor),
        start,
    }
}

// world-callbacks/r4_kilmaresh_masks.json, statue-40036
#[test]
fn blessing_a_statue_counts_it_once_and_keeps_the_tool() -> TestResult {
    const AT: TilePos = tile(33854, 31521, -9);
    const TOOL: &str = "oteryn:item.tibia.i31414";
    const FAVOR: &str = "oteryn:quest-progress/crystalserver/kilmaresh/sixth/favor";
    const STATUES: &str = "oteryn:quest-progress/crystalserver/kilmaresh/sixth/blessed_statues";
    walk("bless-statue", around(AT, tile(33854, 31522, -9)), |w| {
        Box::pin(async move {
            w.remember(&[(FAVOR, 5), (STATUES, 0)]).await?;
            w.give(TOOL, AT).await?;
            assert_eq!(w.use_tool(TOOL, AT, 2).await?, Committed);
            assert_eq!(w.track(&format!("{STATUES}/40036")).await?, Some(1));
            assert_eq!(w.use_tool(TOOL, AT, 2).await?, Rejected);
            assert_eq!(w.track(FAVOR).await?, Some(6));
            assert_eq!(w.track(STATUES).await?, Some(1));
            assert_eq!(quantity(w.h, 31414).await?, 1);
            Ok(())
        })
    })
}

// world-callbacks/the-first-dragon.json, first-dragon-lair-offer-tooth and -horn
#[test]
fn tooth_altar_refuses_the_horn_and_advances_cave_access() -> TestResult {
    const AT: TilePos = tile(33048, 32712, -3);
    const TOOTH: &str = "oteryn:item.tibia.i24940";
    const HORN: &str = "oteryn:item.tibia.i24941";
    const ACCESS: &str = "oteryn:quest-progress/quest/u11_02/the_first_dragon/access_cave";
    const OFFERED: &str = "oteryn:quest-progress/quest/u11_02/the_first_dragon/tooth";
    walk("offer-tooth", around(AT, tile(33048, 32713, -3)), |w| {
        Box::pin(async move {
            w.give(HORN, AT).await?;
            w.give(TOOTH, AT).await?;
            assert_eq!(w.use_tool(HORN, AT, 1).await?, NothingToUse);
            assert_eq!(w.track(OFFERED).await?, None);
            assert_eq!(quantity(w.h, 24941).await?, 1);
            let command = crate::gameplay_transport::connection::UseCommand {
                game_session_id: w.admitted.game_session_id,
                command_id: w.admitted.continuity.next_command_id,
                item_fence: w.admitted.item_fence,
            };
            let (result, payload) = w.use_tool_command(TOOTH, AT, 1).await?;
            assert_eq!(result, Committed);
            assert_eq!(quantity(w.h, 24940).await?, 0);
            // Bypass the connection's duplicate cache. With no live handle the
            // carried owner can only commit from the original durable receipt.
            let intent = oteryn_protocol_oteryn::world_object::decode_use_intent_target(
                w.admitted.continuity.selected_capabilities.as_slice(),
                &payload,
            )
            .map_err(super::fixture::debug)?;
            let replay = w
                .owner
                .tame_mount_impl(
                    w.admitted.runtime_actor.ok_or("actor")?,
                    command,
                    intent,
                    None,
                    None,
                    false,
                )
                .await
                .map_err(|_| "receipt read")?;
            assert_eq!(replay.map(|outcome| outcome.disposition), Some(Committed));
            assert_eq!(w.track(OFFERED).await?, Some(1));
            assert_eq!(w.track(ACCESS).await?, Some(1));
            assert_eq!(quantity(w.h, 24940).await?, 0);
            Ok(())
        })
    })
}

// world-callbacks/sea-serpent.json, sea-serpent-bait
#[test]
fn setting_bait_preserves_the_hunt_stage() -> TestResult {
    const AT: TilePos = tile(31942, 31041, -6);
    const BAIT: &str = "oteryn:item.tibia.i939";
    const STAGE: &str = "oteryn:quest-progress/sea-serpent/quest-line";
    walk("set-bait", around(AT, tile(31942, 31042, -6)), |w| {
        Box::pin(async move {
            w.remember(&[(STAGE, 1)]).await?;
            w.give(BAIT, AT).await?;
            assert_eq!(w.use_tool(BAIT, AT, 1).await?, Committed);
            assert_eq!(
                w.track("oteryn:quest-progress/sea-serpent/bait").await?,
                Some(1)
            );
            assert_eq!(w.track(STAGE).await?, Some(1));
            assert_eq!(quantity(w.h, 939).await?, 0);
            Ok(())
        })
    })
}

// world-callbacks/r4_dream_courts_lake.json, lake-33554-32559
#[test]
fn acid_rod_reads_the_lake_word_from_the_bank() -> TestResult {
    const AT: TilePos = tile(33554, 32559, -15);
    const ROD: &str = "oteryn:item.tibia.i29950";
    const WORDS: &str = "oteryn:quest-progress/quest/u12_00/the_dream_courts/burried_catedral";
    walk("lake-word", around(AT, tile(33554, 32556, -15)), |w| {
        Box::pin(async move {
            let count = format!("{WORDS}/word_count");
            w.remember(&[(&count, 0)]).await?;
            w.give(ROD, AT).await?;
            assert_eq!(w.use_tool(ROD, AT, 0).await?, Committed);
            assert_eq!(w.track(&format!("{WORDS}/lake_word")).await?, Some(1));
            assert_eq!(w.track(&count).await?, Some(1));
            assert_eq!(quantity(w.h, 29950).await?, 1);
            Ok(())
        })
    })
}

// authored-world-callbacks.json, authored-ferumbras-basin/33487-32788
#[test]
fn fire_bug_lights_a_basin_and_stays_in_the_pack() -> TestResult {
    const AT: TilePos = tile(33487, 32788, -11);
    const BUG: &str = "oteryn:item.tibia.i5467";
    walk("light-basin", around(AT, tile(33488, 32788, -11)), |w| {
        Box::pin(async move {
            w.remember(&[("oteryn:quest-progress/fa/spirit-animal", 1)])
                .await?;
            w.give(BUG, AT).await?;
            assert_eq!(w.shows(AT, 1), Some(22875));
            assert_eq!(w.use_tool(BUG, AT, 1).await?, Committed);
            assert_eq!(w.shows(AT, 1), Some(22876));
            assert_eq!(w.track("oteryn:quest-progress/fa/basins").await?, Some(1));
            assert_eq!(quantity(w.h, 5467).await?, 1);
            Ok(())
        })
    })
}

// carried-tool-routes.json routes the waters of the Cults row for its own tool only.
#[test]
fn quest_water_keeps_the_ordinary_rod_and_empty_vessel() -> TestResult {
    use crate::gameplay_transport::item_craft::FISHING_CREDIT_ATTEMPTS;
    const AT: TilePos = tile(33485, 32277, -10);
    const ROD: &str = "oteryn:item.tibia.i3483";
    const WORM: &str = "oteryn:item.tibia.i3492";
    const VIAL: &str = "oteryn:item.tibia.i2874";
    walk("quest-water", around(AT, tile(33484, 32277, -10)), |w| {
        Box::pin(async move {
            for item in [ROD, WORM, VIAL] {
                w.give(item, AT).await?;
            }
            // The try is counted for a catch and for a miss, so it proves the fishing owner ran.
            FISHING_CREDIT_ATTEMPTS
                .scope(std::cell::Cell::new(0), async {
                    let result = w.use_tool(ROD, AT, 0).await?;
                    assert!(matches!(result, Committed | NothingToUse), "{result:?}");
                    assert_eq!(FISHING_CREDIT_ATTEMPTS.with(std::cell::Cell::get), 1);
                    Ok::<_, Box<dyn std::error::Error>>(())
                })
                .await?;
            assert_eq!(w.use_tool(VIAL, AT, 0).await?, Committed);
            let filled: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM game_item_fluid_states f
                 JOIN game_item_instances i USING(item_instance_id)
                 WHERE i.lifecycle=1 AND i.definition_production_key=$1 AND f.fluid_subtype=1",
            )
            .bind(VIAL)
            .fetch_one(&w.h.pool)
            .await?;
            assert_eq!(filled, 1);
            Ok(())
        })
    })
}

// world-callbacks/r4_forgotten_knowledge_cage.json, free-parrot
#[test]
fn birdcage_frees_the_parrot_at_the_tree() -> TestResult {
    const AT: TilePos = tile(32737, 32117, -10);
    const COUNT: &str = "oteryn:quest-progress/quest/u11_02/forgotten_knowledge/bird_counter";
    // Forgotten Knowledge admission requires Premium (forgotten_knowledge_old_silver_key.json).
    super::source_map_walk_fixtures::walk_premium(
        "free-parrot",
        around(AT, tile(32736, 32117, -10)),
        |w| {
            Box::pin(async move {
                w.give("oteryn:item.tibia.i23813", AT).await?;
                assert_eq!(
                    w.use_tool("oteryn:item.tibia.i23813", AT, 1).await?,
                    Committed
                );
                assert_eq!(w.track(COUNT).await?, Some(1));
                assert_eq!(quantity(w.h, 23813).await?, 0);
                assert_eq!(quantity(w.h, 23812).await?, 1);
                Ok(())
            })
        },
    )
}

// source_world_crop::compiled_region requires one region. The pools lie
// two tiles east of the western edge of region-z10-x130-y121.b3.
fn pool_place(at: TilePos) -> Place {
    Place {
        from: tile(at.x - 2, at.y - 3, at.floor),
        ..around(at, tile(33281, 31037, -10))
    }
}

async fn purify(w: &mut Walk<'_, '_, '_, '_>, pool: TilePos) -> TestResult {
    const COAL: &str = "oteryn:item.tibia.i11334";
    const STAGE: &str = "oteryn:quest-progress/quest/u8_6/wrath_of_the_emperor/questline";
    const MISSION: &str = "oteryn:quest-progress/quest/u8_6/wrath_of_the_emperor/mission02";
    w.remember(&[(STAGE, 4), (MISSION, 1)]).await?;
    w.give(COAL, pool).await?;
    assert_eq!(w.use_tool(COAL, pool, 0).await?, Committed);
    assert_eq!(w.track(STAGE).await?, Some(5));
    assert_eq!(w.track(MISSION).await?, Some(2));
    assert_eq!(quantity(w.h, 11334).await?, 0);
    Ok(())
}

// world-callbacks/r4_wrath_of_the_emperor.json, wrath-rebel-pool-31036
#[test]
fn sacred_coal_purifies_the_north_rebel_pool() -> TestResult {
    const AT: TilePos = tile(33282, 31036, -10);
    walk("rebel-pool", pool_place(AT), |w| Box::pin(purify(w, AT)))
}

// world-callbacks/r4_wrath_of_the_emperor.json, wrath-rebel-pool-31037
#[test]
fn sacred_coal_purifies_the_south_rebel_pool() -> TestResult {
    const AT: TilePos = tile(33282, 31037, -10);
    walk("rebel-pool", pool_place(AT), |w| Box::pin(purify(w, AT)))
}
