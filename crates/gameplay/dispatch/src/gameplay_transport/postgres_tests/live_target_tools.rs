//! The `live_target` rows of the Gnome base, from the wire to the stored values. The rows belong
//! to the content of Bigfoot's Burden.
use super::TestResult;
use super::source_map_walk_fixtures::{Place, Walk, tile, walk};
use crate::map::overlay::TilePos;
use oteryn_protocol_oteryn::world_object::UseDisposition;

const BURDEN: &str = "oteryn:quest-progress/quest/u9_60/bigfoots_burden";

// Crystal actions_spores.lua:15-25: any other object ruins the collection.
#[test]
fn a_spore_kit_on_a_wrong_object_starts_again() -> TestResult {
    walk(
        "bigfoot-spoiled-kit",
        Place {
            from: tile(32895, 31893, -11),
            to: tile(32913, 31911, -11),
            start: tile(32905, 31902, -11),
        },
        |walk| Box::pin(spoil(walk, tile(32904, 31902, -11))),
    )
}

async fn spoil(walk: &mut Walk<'_, '_, '_, '_>, mushroom: TilePos) -> TestResult {
    let mission = format!("{BURDEN}/mission_spore_gathering");
    let count = format!("{BURDEN}/spore_count");
    walk.remember(&[(&mission, 1), (&count, 2)]).await?;
    walk.give("oteryn:item.tibia.i15819", mushroom).await?;
    // The kit goes back to the empty one, and that one still answers.
    for kit in ["oteryn:item.tibia.i15819", "oteryn:item.tibia.i15817"] {
        assert_eq!(
            walk.use_tool(kit, mushroom, 1).await?,
            UseDisposition::Committed
        );
        assert_eq!(
            walk.lines(),
            ["You have gathered the wrong spores. You ruined your collection."]
        );
        assert_eq!(walk.track(&count).await?, Some(0));
    }
    Ok(())
}

// Crystal actions_pig.lua:3-20.
#[test]
fn a_pig_eats_the_truffles_and_goes() -> TestResult {
    walk(
        "bigfoot-truffles",
        Place {
            from: tile(32837, 31813, -14),
            to: tile(32855, 31831, -14),
            start: tile(32847, 31822, -14),
        },
        |walk| Box::pin(feed(walk, tile(32846, 31822, -14))),
    )
}

async fn feed(walk: &mut Walk<'_, '_, '_, '_>, pig: TilePos) -> TestResult {
    const TRUFFLES: &str = "oteryn:item.tibia.i15828";
    let mission = format!("{BURDEN}/mission_mushroom_digger");
    let count = format!("{BURDEN}/mushroom_count");
    walk.remember(&[(&mission, 1), (&count, 1)]).await?;
    walk.give(TRUFFLES, pig).await?;
    assert_eq!(walk.shows(pig, 2), Some(15830));
    assert_eq!(
        walk.use_tool(TRUFFLES, pig, 2).await?,
        UseDisposition::Committed
    );
    assert_eq!(walk.lines(), ["The little pig happily eats the truffles."]);
    assert_eq!(walk.shows(pig, 2), Some(15701));
    // Nothing is left to feed until the next pig comes.
    assert_ne!(
        walk.use_tool(TRUFFLES, pig, 2).await?,
        UseDisposition::Committed
    );
    assert_eq!(walk.track(&count).await?, Some(2));
    Ok(())
}
