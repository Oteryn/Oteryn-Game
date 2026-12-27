//! The `use_start` and `stagger` rows of the Gnome base, from the wire to the map. The rows
//! belong to the content of Bigfoot's Burden.
use super::TestResult;
use super::source_map_walk_fixtures::{Place, Walk, tile, walk};
use crate::map::overlay::TilePos;
use oteryn_protocol_oteryn::world_object::UseDisposition;
use oteryn_protocol_oteryn::world_spatial::StepDirection;
use std::collections::BTreeSet;

// Crystal movements_task_endurance.lua:1-34.
#[test]
fn the_endurance_floor_throws_the_player_about() -> TestResult {
    const BEFORE: TilePos = tile(32750, 31779, -11);
    walk(
        "bigfoot-endurance",
        Place {
            from: tile(32742, 31770, -11),
            to: tile(32758, 31790, -11),
            start: BEFORE,
        },
        |walk| Box::pin(endure(walk, BEFORE)),
    )
}

async fn endure(walk: &mut Walk<'_, '_, '_, '_>, before: TilePos) -> TestResult {
    let entered = tile(before.x, before.y + 1, before.floor);
    let thrown = tile(before.x, before.y + 2, before.floor);
    let mut landings = BTreeSet::new();
    for _ in 0..40 {
        walk.stand(before).await?;
        walk.step(StepDirection::South).await?;
        let mut landed = None;
        for at in [before, entered, thrown] {
            if walk.is_at(at).await? {
                landed = Some(at.y);
            }
        }
        let landed = landed.ok_or("the floor throws the player nowhere else")?;
        let lines = walk.lines();
        if landed != before.y {
            assert!(lines.is_empty(), "only a fall backwards gasps: {lines:?}");
        }
        assert!(lines.iter().all(|line| line == "<gasp>"), "{lines:?}");
        landings.insert(landed);
    }
    assert_eq!(
        landings,
        BTreeSet::from([before.y, entered.y, thrown.y]),
        "each of the three ends comes up in forty steps"
    );
    Ok(())
}

// Crystal actions_mushroom.lua:9-22.
#[test]
fn a_mushroom_gives_one_spore_and_then_makes_the_player_wait() -> TestResult {
    const MUSHROOM: TilePos = tile(32904, 31902, -11);
    walk(
        "bigfoot-mushroom",
        Place {
            from: tile(32895, 31893, -11),
            to: tile(32913, 31911, -11),
            start: tile(32905, 31902, -11),
        },
        |walk| Box::pin(pick(walk, MUSHROOM)),
    )
}

async fn pick(walk: &mut Walk<'_, '_, '_, '_>, mushroom: TilePos) -> TestResult {
    assert_eq!(
        walk.use_object(mushroom, 1).await?,
        UseDisposition::Committed
    );
    assert_eq!(walk.lines(), Vec::<String>::new());
    walk.pass(60)?;
    assert_ne!(
        walk.use_object(mushroom, 1).await?,
        UseDisposition::Committed
    );
    assert_eq!(
        walk.lines(),
        ["You have to wait to extract spores from this mushroom."]
    );
    Ok(())
}
