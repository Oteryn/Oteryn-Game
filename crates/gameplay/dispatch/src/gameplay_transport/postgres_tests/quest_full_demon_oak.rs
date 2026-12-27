//! Slice through the blocked first visit. Crystal 201189f8 movements_entrance.lua:22-40
//! admits a Holy Icon before Oldrak. The current callback only admits returning players.
use super::TestResult;
use super::m39_bone_journey_fixtures::carried;
use super::quest_world_callbacks_fixtures::callback;
use super::source_map_walk_fixtures::{Place, Walk, tile, walk_premium};
use oteryn_gameplay_quests::quest::{step_hazards, world_callbacks::HarmElement};
use oteryn_protocol_oteryn::world_spatial::StepDirection;
use std::time::Instant;

const NAME: &str = "demon-oak-first-visit";
// Crystal 201189f8 movements_entrance.lua and killing-in-the-name-of.json, Demons.
const HOLY_ICON: u32 = 9388;

#[test]
fn demon_oak_first_visit() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let entrance = callback("demon-oak/enter")?;
    let at = entrance.selector.native.ok_or("entrance")?.position;
    let outside = entrance.failure_teleport.ok_or("kick")?;
    let inside = entrance.teleport.ok_or("arena")?;
    let start = Instant::now();
    let result = walk_premium(
        NAME,
        Place {
            from: tile(at.x, outside.y, at.floor),
            to: tile(at.x, inside.y, at.floor),
            start: tile(at.x, at.y - 1, at.floor),
        },
        |walk| Box::pin(visit(walk)),
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED {NAME} duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

async fn visit(walk: &mut Walk<'_, '_, '_, '_>) -> TestResult {
    let entrance = callback("demon-oak/enter")?;
    let binding = entrance.selector.native.ok_or("entrance")?;
    let at = binding.position;
    let outside = entrance.failure_teleport.ok_or("kick")?;
    let progress = entrance
        .storage
        .iter()
        .find(|s| !s.preserve)
        .ok_or("entry progress")?;
    assert_eq!(
        walk.shows(tile(at.x, at.y, at.floor), binding.ordinal),
        Some(binding.appearance)
    );
    // Crystal movements_area_damage.lua:9-17. Check the loaded rule without relying
    // on the random hit occurring during this particular walk.
    let hazards = step_hazards::at(at, &[binding.appearance]);
    let [roots] = hazards.as_slice() else {
        return Err("expected one root hazard on the entrance ground".into());
    };
    let harm = roots.harm.ok_or("root damage")?;
    assert_eq!(roots.one_in, 24);
    assert_eq!(harm.element, HarmElement::Earth);
    assert_eq!(
        (harm.minimum, harm.maximum, harm.effect),
        (270, 310, Some(51))
    );

    // Fandom: the quest needs Premium, and the last cut earns Herbicide from any side.
    assert!(entrance.requires_premium);
    for side in ["bird", "face", "left", "right"] {
        let cut = callback(&format!("demon-oak/{side}/clear"))?;
        assert_eq!(cut.achievements, ["oteryn:achievement/herbicide"], "{side}");
    }

    super::questpc6_fibula_route_fixtures::level(
        walk.owner,
        walk.admitted,
        entrance.minimum_level.ok_or("minimum level")?,
    )
    .await?;
    assert_eq!(walk.track(&progress.track).await?, None);
    assert_eq!(carried(walk.h, HOLY_ICON).await?, 0);
    walk.step(StepDirection::South).await?;
    assert!(
        walk.is_at(tile(outside.x, outside.y, outside.floor))
            .await?
    );
    assert_eq!(walk.track(&progress.track).await?, None);
    walk.give(
        &format!("oteryn:item.tibia.i{HOLY_ICON}"),
        tile(outside.x, outside.y, outside.floor),
    )
    .await?;
    assert_eq!(carried(walk.h, HOLY_ICON).await?, 1);
    for _ in outside.y..at.y {
        walk.step(StepDirection::South).await?;
    }
    // The missing first-visit branch sends even this eligible player back.
    // Verify the refusal is atomic at the boundary of the playable slice.
    assert!(
        walk.is_at(tile(outside.x, outside.y, outside.floor))
            .await?
    );
    for guard in &entrance.storage {
        assert_eq!(walk.track(&guard.track).await?, None, "{}", guard.track);
    }
    assert_eq!(carried(walk.h, HOLY_ICON).await?, 1);
    eprintln!(
        "DEMON_OAK_FIRST_VISIT_BLOCKED quest={} icon retained, no progress",
        entrance.quest
    );
    Ok(())
}
