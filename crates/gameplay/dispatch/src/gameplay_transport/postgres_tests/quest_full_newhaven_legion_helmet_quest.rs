//! Newhaven Legion Helmet Quest/Spoiler requires Protect the Village and Lost Wisdom.
//! The mapped legiondawnport claim is in another cave. Stop before the unbound
//! Newhaven climb instead of moving this character to the Sanctuary reward.
use super::{
    TestResult,
    classic_quests_fixtures::{install_positions, talk},
    fixture::{Harness, debug, id},
    questpc7_outfit_items_fixtures::quantity,
    source_map_walk_fixtures::{Place, Walk, tile, walk},
};
use crate::map::overlay::TilePos;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_protocol_oteryn::world_object::UseDisposition;
use oteryn_protocol_oteryn::world_spatial::StepDirection;
use std::time::Instant;

#[test]
fn newhaven_legion_helmet_prerequisites() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let name = "newhaven_legion_helmet_prerequisites";
    let start = Instant::now();
    let guard = placement(GUARD)?;
    let teacher = placement(VIOLA)?;
    let book = book_chest()?;
    let place = Place {
        from: tile(guard.x - 1, STAIRS.y - 1, guard.floor),
        to: tile(book.x, teacher.y, CLIMB.floor),
        start: tile(guard.x - 1, guard.y, guard.floor),
    };
    let result = walk(name, place, |w| Box::pin(journey(w)));
    eprintln!(
        "POSTGRES_CASE_COMPLETED {name} duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

fn placement(key: &str) -> TestResult<Position> {
    let npc = super::npc_placement_fixtures::published(key)?.ok_or("Newhaven NPC")?;
    let cell = &npc["cell"];
    Ok(Position {
        x: serde_json::from_value(cell["x"].clone())?,
        y: serde_json::from_value(cell["y"].clone())?,
        floor: -serde_json::from_value::<i8>(cell["floor"].clone())?,
    })
}

async fn experience(h: &Harness) -> TestResult<i64> {
    Ok(sqlx::query_scalar("SELECT total_experience FROM game_character_progression_state WHERE character_id=encode($1,'hex')::uuid")
        .bind(id(41).as_slice()).fetch_one(&h.pool).await?)
}

async fn wisdom_stage(h: &Harness) -> TestResult<i16> {
    Ok(sqlx::query_scalar(
        "SELECT stage FROM game_character_viola WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(id(41).as_slice())
    .fetch_one(&h.pool)
    .await?)
}

const GUARD: &str = "oteryn:npc.gustavo_the_guard";
const VIOLA: &str = "oteryn:npc.viola";
const STAGE: &str = "oteryn:quest-progress/newhaven/protect-the-village";
const KILLS: &str = "oteryn:quest-progress/newhaven/protect-the-village/kills";

// Fandom Newhaven Legion Helmet Quest/Spoiler, Mapper 127.86/126.162/7
// and 127.68/126.189/6. These map cells have no quest JSON selectors.
const STAIRS: TilePos = tile(32598, 32418, -7);
const CLIMB: TilePos = tile(32580, 32445, -6);

fn book_chest() -> TestResult<TilePos> {
    let book: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/quests/viola-book.json"
    )))?;
    let (x, y, floor) = serde_json::from_value(book["position"].clone())?;
    Ok(tile(x, y, floor))
}

async fn journey(w: &mut Walk<'_, '_, '_, '_>) -> TestResult {
    let guard = placement(GUARD)?;
    let teacher = placement(VIOLA)?;
    let h = w.h;
    let [gustavo, viola] =
        install_positions(w.owner, w.admitted, [GUARD, VIOLA], [guard, teacher]).await?;
    let native = w
        .owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .ok_or("native generation")?;
    native
        .install_companion_policies(&mut *w.owner.runtime.lock().await)
        .map_err(debug)?;
    talk(w.owner, w.admitted, gustavo, 10, "hi").await?;
    talk(w.owner, w.admitted, gustavo, 11, "goblins").await?;
    assert_eq!(w.track(STAGE).await?.ok_or("Protect the Village")?, 1);
    let rings = quantity(h, 52732).await?;
    for credit in 1..=20 {
        let creature = if credit % 2 == 0 {
            "oteryn:creature.muglex_clan_assassin"
        } else {
            "oteryn:creature.muglex_clan_footman"
        };
        super::creature_death_fixtures::death(w.owner, w.admitted, creature, 88100 + credit)
            .await?;
        assert_eq!(
            w.track(KILLS).await?.ok_or("Muglex credit")?,
            i64::try_from(credit)?
        );
        if credit == 19 {
            talk(w.owner, w.admitted, gustavo, 12, "hi").await?;
            talk(w.owner, w.admitted, gustavo, 13, "mission").await?;
            assert_eq!(w.track(STAGE).await?.ok_or("Protect the Village")?, 1);
            assert_eq!(quantity(h, 52732).await?, rings);
        }
    }
    let before = experience(h).await?;
    talk(w.owner, w.admitted, gustavo, 14, "hi").await?;
    for command in [15, 16] {
        talk(w.owner, w.admitted, gustavo, command, "goblins").await?;
        assert_eq!(w.track(STAGE).await?.ok_or("Protect the Village")?, 2);
        assert_eq!(quantity(h, 52732).await?, rings + 1);
        assert_eq!(experience(h).await?, before + 800);
    }

    // Only travel between distant sites is prepared. Acquire the book via command 2.
    let outside = tile(teacher.x - 1, teacher.y, teacher.floor);
    w.stand(outside).await?;
    talk(w.owner, w.admitted, viola, 20, "hi").await?;
    talk(w.owner, w.admitted, viola, 21, "mission").await?;
    talk(w.owner, w.admitted, viola, 22, "yes").await?;
    assert_eq!(wisdom_stage(h).await?, 1);
    let book = book_chest()?;
    w.stand(tile(book.x, book.y + 1, book.floor)).await?;
    assert_eq!(w.use_object(book, 2).await?, UseDisposition::Committed);
    assert_eq!(w.use_object(book, 2).await?, UseDisposition::NothingToUse);
    assert_eq!(quantity(h, 51977).await?, 1);
    w.stand(outside).await?;
    talk(w.owner, w.admitted, viola, 23, "hi").await?;
    talk(w.owner, w.admitted, viola, 24, "mission").await?;
    talk(w.owner, w.admitted, viola, 25, "yes").await?;
    assert_eq!(wisdom_stage(h).await?, 2);
    assert!(
        talk(w.owner, w.admitted, viola, 26, "mission")
            .await?
            .join(" ")
            .contains("already")
    );
    assert_eq!(quantity(h, 51977).await?, 0);
    assert_eq!(quantity(h, 3572).await?, 1);
    assert_eq!(experience(h).await?, before + 1600);
    assert_eq!(
        quantity(h, 3374).await?,
        0,
        "no helmet from either prerequisite"
    );

    // Prepare a purchased rope and shorten the walk to the mine entrance.
    let approach = tile(STAIRS.x, STAIRS.y - 1, STAIRS.floor);
    w.stand(approach).await?;
    let rope = "oteryn:item.tibia.i3003";
    w.give(rope, approach).await?;
    w.step(StepDirection::South).await?;
    assert!(w.is_at(tile(STAIRS.x, STAIRS.y + 2, CLIMB.floor)).await?);

    // The published map currently has a wall at the documented rope spot.
    let near = tile(CLIMB.x, CLIMB.y - 1, CLIMB.floor);
    w.stand(near).await?;
    let outcome = w.use_tool(rope, CLIMB, 0).await?;
    assert_eq!(outcome, UseDisposition::NothingToUse);
    assert!(w.is_at(near).await?);
    assert_eq!(quantity(h, 3374).await?, 0);
    Ok(())
}
