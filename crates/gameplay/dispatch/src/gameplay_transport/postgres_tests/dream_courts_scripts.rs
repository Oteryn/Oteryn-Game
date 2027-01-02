//! The Dream Courts rows that share an object between players, from the wire to the map.
use super::TestResult;
use super::qengine_voucher_stories_fixtures::quantity;
use super::source_map_walk_fixtures::{Place, Walk, tile, walk};
use crate::map::overlay::TilePos;
use oteryn_protocol_oteryn::world_object::UseDisposition;

const COURTS: &str = "oteryn:quest-progress/quest/u12_00/the_dream_courts";

fn around(at: TilePos, start: TilePos) -> Place {
    Place {
        from: tile(at.x - 9, at.y - 9, at.floor),
        to: tile(at.x + 9, at.y + 9, at.floor),
        start,
    }
}

// Crystal actions_golden_idol.lua:27-61.
#[test]
fn an_altar_takes_one_golden_idol_and_shows_it_for_a_minute() -> TestResult {
    const ALTAR: TilePos = tile(32591, 32629, -9);
    walk(
        "dream-courts-idols",
        around(ALTAR, tile(32591, 32628, -9)),
        |walk| Box::pin(place_idols(walk, ALTAR, tile(32591, 32621, -9))),
    )
}

async fn place_idols(
    walk: &mut Walk<'_, '_, '_, '_>,
    first: TilePos,
    second: TilePos,
) -> TestResult {
    const IDOL: &str = "oteryn:item.tibia.i29299";
    let count = format!("{COURTS}/haunted_house/idol_count");
    walk.give(IDOL, first).await?;
    walk.give(IDOL, first).await?;
    assert_eq!(
        walk.use_tool(IDOL, first, 0).await?,
        UseDisposition::Committed
    );
    assert_eq!(walk.track(&count).await?, Some(1));
    assert_ne!(
        walk.use_tool(IDOL, first, 0).await?,
        UseDisposition::Committed,
        "an altar that holds an idol takes no other"
    );
    assert_eq!(quantity(walk.h, 29299).await?, 1, "the refused idol stays");
    assert_eq!(walk.track(&count).await?, Some(1));
    walk.stand(tile(second.x, second.y - 1, second.floor))
        .await?;
    assert_eq!(
        walk.use_tool(IDOL, second, 0).await?,
        UseDisposition::Committed
    );
    assert_eq!(walk.track(&count).await?, Some(2));
    assert_eq!(quantity(walk.h, 29299).await?, 0);
    Ok(())
}

// Crystal actions_door_invisible.lua:7-26.
#[test]
fn the_lantern_door_counts_once_and_then_leads_to_both_sides() -> TestResult {
    const DOOR: TilePos = tile(32061, 31938, -14);
    walk(
        "dream-courts-lantern-door",
        around(DOOR, tile(32060, 31938, -14)),
        |walk| Box::pin(cross(walk, DOOR)),
    )
}

async fn cross(walk: &mut Walk<'_, '_, '_, '_>, door: TilePos) -> TestResult {
    let count = format!("{COURTS}/the_seven_keys/count");
    let west = tile(door.x - 1, door.y, door.floor);
    walk.give("oteryn:item.tibia.i23738", west).await?;
    assert_eq!(walk.use_object(door, 1).await?, UseDisposition::Committed);
    assert!(walk.is_at(west).await?, "the first use only opens the door");
    assert_eq!(walk.track(&count).await?, Some(1));
    walk.pass(2)?;
    assert_eq!(walk.use_object(door, 1).await?, UseDisposition::Committed);
    assert!(walk.is_at(tile(door.x + 3, door.y, door.floor)).await?);
    walk.stand(tile(door.x + 1, door.y, door.floor)).await?;
    walk.pass(2)?;
    assert_eq!(walk.use_object(door, 1).await?, UseDisposition::Committed);
    assert!(walk.is_at(tile(door.x - 3, door.y, door.floor)).await?);
    assert_eq!(walk.track(&count).await?, Some(1), "a passage is no key");
    Ok(())
}

// Crystal actions_sacrophagus_use.lua:28-54.
#[test]
fn a_sarcophagus_gives_a_key_or_a_mummy_and_then_rests() -> TestResult {
    const TOMB: TilePos = tile(33081, 32349, -8);
    walk(
        "dream-courts-sarcophagus",
        // The room of the tomb. Decorations further north have no item definition.
        Place {
            from: tile(TOMB.x - 3, TOMB.y - 3, TOMB.floor),
            to: tile(TOMB.x + 3, TOMB.y + 3, TOMB.floor),
            start: tile(33082, 32349, -8),
        },
        |walk| Box::pin(open_tomb(walk, TOMB)),
    )
}

async fn open_tomb(walk: &mut Walk<'_, '_, '_, '_>, tomb: TilePos) -> TestResult {
    const CURSE: &str = "The curse of disturbing this fragile, ancient peace is your price to pay!";
    const RESTS: &str = "The opening of the last sarcophagus still haunts you. Wait some time for your spirits to return.";
    let stage = format!("{COURTS}/haunted_house/questline");
    walk.remember(&[(stage.as_str(), 1)]).await?;
    walk.lines();
    assert_eq!(walk.use_object(tomb, 1).await?, UseDisposition::Committed);
    let cursed = walk.lines().iter().any(|line| line == CURSE);
    let keys = quantity(walk.h, 29351).await?;
    assert_eq!(keys, i64::from(!cursed), "one draw, one outcome");
    // The row stores the second of the last use, so the next use needs a later one.
    tokio::time::sleep(std::time::Duration::from_millis(1_100)).await;
    walk.pass(2)?;
    assert_ne!(walk.use_object(tomb, 1).await?, UseDisposition::Committed);
    assert!(walk.lines().iter().any(|line| line == RESTS));
    assert_eq!(quantity(walk.h, 29351).await?, keys);
    Ok(())
}
