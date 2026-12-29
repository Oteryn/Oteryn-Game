//! Start at the sulphur pool with Premium. Prepare levels, travel between distant
//! places and the three purchased ingredients. No victory or access is seeded.
use super::TestResult;
use super::fixture::debug;
use super::quest_world_callbacks_fixtures::input_item;
use super::questpc6_fibula_route_fixtures::level;
use super::the_way_of_the_monk_journey_fixtures::{Journey, run};
use oteryn_gameplay_quests::quest::{
    source_deaths,
    world_callbacks::{Callback, Offering, Position, embedded_callbacks},
};
use oteryn_protocol_oteryn::{world_object::UseDisposition, world_spatial::StepDirection};

fn crossing(suffix: &str) -> TestResult<&'static Callback> {
    embedded_callbacks()?
        .iter()
        .find(|row| row.key.ends_with(suffix))
        .ok_or_else(|| "advisor crossing".into())
}

#[test]
fn royal_bounacean_forest_access() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let entry = crossing("/royal-bounacean-advisor/forest-entry")?;
    let exit = crossing("/royal-bounacean-advisor/forest-return")?;
    assert_eq!(entry.quest, exit.quest);
    let pool = entry.selector.position.ok_or("sulphur pool")?;
    let forest = entry.teleport.ok_or("forest landing")?;
    let victory = source_deaths::rules()?
        .iter()
        .find(|r| r.quest == entry.quest && r.transition.ends_with("/first-victory"))
        .ok_or("first victory")?;
    let [x, y, _, _, z] = victory.room.ok_or("Yselda room")?;
    let areas = vec![
        (pool.x, pool.y),
        (forest.x, forest.y),
        (u16::try_from(x)?, u16::try_from(y)?),
    ];
    run(
        "royal_bounacean_forest_access",
        &entry.quest,
        areas,
        async move |j| {
            let approach = Position {
                x: pool.x + 1,
                ..pool
            };
            let minimum = entry.minimum_level.ok_or("forest level")?;
            j.seat(approach).await?;
            assert!(j.journal().await?.is_none());
            level(&j.owner, &mut j.admitted, minimum - 1).await?;
            j.step(StepDirection::West).await?;
            assert_eq!(j.position().await?, approach, "underlevel return");
            level(&j.owner, &mut j.admitted, minimum).await?;
            j.step(StepDirection::West).await?;
            assert_eq!(j.position().await?, forest, "forest entry");
            assert_eq!(
                exit.selector.position,
                Some(Position {
                    y: forest.y + 1,
                    ..forest
                })
            );
            j.step(StepDirection::South).await?;
            assert_eq!(j.position().await?, exit.teleport.ok_or("return landing")?);
            j.seat(approach).await?;
            j.step(StepDirection::West).await?;
            assert_eq!(j.position().await?, forest);
            let (kettle, ordinal) = kettle_near_room(j, x, y, z)?;
            check_soup(j, kettle, ordinal).await?;
            assert!(j.journal().await?.is_none());
            let track = &victory.effects.first().ok_or("victory stage")?.track;
            let progress: Option<i64> = sqlx::query_scalar(
                "SELECT value FROM game_character_quest_tracks WHERE track_key=$1 LIMIT 1",
            )
            .bind(track)
            .fetch_optional(&j.h.pool)
            .await?;
            assert_eq!(progress, None);
            let granted: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM game_account_appearance_unlocks
                 WHERE unlock_key LIKE 'oteryn:outfit.royal_bounacean_advisor/quest-grant/%')",
            )
            .fetch_one(&j.h.pool)
            .await?;
            assert!(!granted);
            Ok(())
        },
    )
}

// Fandom Soup Kettle (11811). Locate the actual placement one floor below
// the lever room, as described by Adventures of Galthen, Forest of Life.
fn kettle_near_room(j: &Journey<'_, '_, '_>, x: i32, y: i32, z: i32) -> TestResult<(Position, u8)> {
    let map = j.owner.bundle_map().ok_or("forest map")?;
    let floor = -i8::try_from(z + 1)?;
    let radius = i32::from(oteryn_world_bundle::sector::SECTOR_SIZE);
    for dx in -radius..=radius {
        for dy in -radius..=radius {
            let p = Position {
                x: u16::try_from(x + dx)?,
                y: u16::try_from(y + dy)?,
                floor,
            };
            if let Some(tile) = map.overlay.base().tile(p.x, p.y, p.floor)
                && let Ok(ordinal) = super::qc_pinned_world::ordinal(tile, 11811, None)
            {
                return Ok((p, ordinal));
            }
        }
    }
    Err("Forest of Life soup kettle".into())
}

async fn check_soup(j: &mut Journey<'_, '_, '_>, kettle: Position, ordinal: u8) -> TestResult {
    let approach = Position {
        x: kettle.x - 1,
        ..kettle
    };
    j.seat(approach).await?;
    let fence = j
        .owner
        .current_quest_fence(j.admitted.game_session_id)
        .await
        .map_err(debug)?
        .ok_or("ingredient fence")?;
    // Fandom Adventures of Galthen Quest/Spoiler and ingredient item pages.
    let ingredients = [(36805, 20), (36806, 10), (36807, 2)];
    for (id, count) in ingredients {
        input_item(
            &j.owner,
            fence.item_fence(),
            &Offering {
                position: approach,
                item: format!("oteryn:item.tibia.i{id}"),
                count,
            },
            u64::from(id),
            true,
        )
        .await?;
    }
    let before = j.inventory().await?;
    for (id, count) in ingredients {
        assert!(before.contains(&(format!("oteryn:item.tibia.i{id}"), i64::from(count))));
        let outcome = super::tibia_tales_fixtures::use_tool_at(
            &mut j.owner,
            &mut j.admitted,
            kettle,
            ordinal,
            id,
        )
        .await?;
        assert_eq!(outcome, UseDisposition::Committed, "ingredient {id}");
    }
    let mut remaining = before;
    for (id, _) in ingredients {
        remaining.retain(|(item, _)| item != &format!("oteryn:item.tibia.i{id}"));
    }
    assert_eq!(j.inventory().await?, remaining);
    j.use_at(kettle, ordinal, UseDisposition::Committed).await?;
    let finish = crossing("/authored-royal-bounacean-advisor/kettle-finish")?;
    let access = finish
        .storage
        .iter()
        .find(|s| !s.preserve)
        .ok_or("soup access")?;
    let saved: i64 = sqlx::query_scalar(
        "SELECT value FROM game_character_quest_tracks WHERE track_key=$1 LIMIT 1",
    )
    .bind(&access.track)
    .fetch_one(&j.h.pool)
    .await?;
    assert_eq!(saved, access.set);
    Ok(())
}
