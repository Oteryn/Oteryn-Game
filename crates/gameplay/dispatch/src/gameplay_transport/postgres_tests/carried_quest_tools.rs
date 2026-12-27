//! Target, ordinal, tool and progress come from the named content/quests callbacks.
//! Each start is an adjacent tile (the north bank for the lake) in content/world/placements.
use super::TestResult;
use super::qengine_voucher_stories_fixtures::quantity;
use super::source_map_walk_fixtures::{Place, tile, walk};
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
            assert_eq!(w.use_tool(TOOTH, AT, 1).await?, Committed);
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
