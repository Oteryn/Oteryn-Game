//! The birch pots of Forgotten Knowledge, from the carried tool to the grown tree.
use super::TestResult;
use super::qengine_voucher_stories_fixtures::quantity;
use super::source_map_walk_fixtures::{Place, Walk, tile, walk_premium};
use crate::map::overlay::TilePos;
use oteryn_protocol_oteryn::world_object::UseDisposition;

const POT: TilePos = tile(32727, 32212, -8);
const SEEDS: &str = "oteryn:item.tibia.i23811";
const PHIAL: &str = "oteryn:item.tibia.i23810";
const PLANTED: &str = "oteryn:quest-progress/quest/u11_02/forgotten_knowledge/plant_counter";

// Crystal forgotten_knowledge/actions_plant.lua:414-437.
#[test]
fn seeds_and_water_grow_one_birch_and_count_it_once() -> TestResult {
    // authored-bindings/forgotten_knowledge_old_silver_key.json requires Premium.
    walk_premium(
        "glade-plants",
        Place {
            from: tile(POT.x - 3, POT.y - 3, POT.floor),
            to: tile(POT.x + 3, POT.y + 3, POT.floor),
            start: tile(POT.x, POT.y + 1, POT.floor),
        },
        |walk| Box::pin(grow(walk)),
    )
}

async fn grow(walk: &mut Walk<'_, '_, '_, '_>) -> TestResult {
    walk.give(SEEDS, POT).await?;
    walk.give(PHIAL, POT).await?;
    assert_eq!(walk.shows(POT, 1), Some(23814));
    assert_ne!(
        walk.use_tool(PHIAL, POT, 1).await?,
        UseDisposition::Committed,
        "an empty pot takes no water"
    );
    assert_eq!(
        walk.use_tool(SEEDS, POT, 1).await?,
        UseDisposition::Committed
    );
    assert_eq!(walk.shows(POT, 1), Some(23816));
    assert_eq!(quantity(walk.h, 23811).await?, 0, "the seeds are spent");
    walk.lines();
    assert_eq!(
        walk.use_tool(PHIAL, POT, 1).await?,
        UseDisposition::Committed
    );
    assert_eq!(walk.shows(POT, 1), Some(23815));
    assert_eq!(quantity(walk.h, 23810).await?, 1, "the phial stays");
    assert_eq!(walk.track(PLANTED).await?, Some(1));
    let grown = "The birch grows as you pour the sparkling water from the phial over it.";
    assert_eq!(walk.lines().iter().filter(|line| *line == grown).count(), 1);
    assert_ne!(
        walk.use_tool(PHIAL, POT, 1).await?,
        UseDisposition::Committed,
        "a grown birch takes no more water"
    );
    assert_eq!(walk.track(PLANTED).await?, Some(1));
    Ok(())
}
