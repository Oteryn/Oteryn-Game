//! Modern Rookgaard starts at Defence. Use the shipped barn and rooftop objects.
use super::fixture::debug;
use super::{
    TestResult,
    classic_quests_fixtures::{install, talk, talk_expecting},
    m39_bone_journey_fixtures::carried,
    quest_world_callbacks_fixtures::callback,
    source_map_walk_fixtures::{Place, Walk, tile, walk},
};
use crate::map::overlay::TilePos;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_quests::quest::{reward_callbacks, world_callbacks::Callback};
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;
use oteryn_protocol_oteryn::world_object::UseDisposition;
use std::time::Instant;

fn at(row: &Callback) -> TestResult<TilePos> {
    let p = row.selector.position.ok_or("missing position")?;
    Ok(tile(p.x, p.y, p.floor))
}

#[test]
fn rookie_guard_from_vascalir() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let started = Instant::now();
    let barn = at(&callback("rookie-stone-pile-1")?)?;
    let roof = at(&callback("rookie-catapult-3")?)?;
    let grease = at(&callback("rookie-grease")?)?;
    let place = Place {
        from: tile(grease.x - 2, grease.y - 2, grease.floor),
        to: tile(roof.x + 3, roof.y + 3, roof.floor),
        start: tile(barn.x + 1, barn.y - 1, barn.floor),
    };
    let result = walk("rookie_guard_from_vascalir", place, |w| Box::pin(play(w)));
    eprintln!(
        "POSTGRES_CASE_COMPLETED rookie_guard_from_vascalir duration={:?} success={}",
        started.elapsed(),
        result.is_ok()
    );
    result
}

async fn xp(w: &Walk<'_, '_, '_, '_>) -> TestResult<i64> {
    // World USE schedules the owner's refresh, which settles pending XP.
    super::questpc8_venore_fixtures::refresh(w.owner, w.admitted).await;
    super::questpc8_venore_fixtures::experience(w.h).await
}

async fn play(w: &mut Walk<'_, '_, '_, '_>) -> TestResult {
    let pile = callback("rookie-stone-pile-1")?;
    let barn = at(&pile)?;
    let ordinal = pile.selector.native.as_ref().ok_or("barn")?.ordinal;
    let mission = &pile.storage[0].track;
    let reward = |key: &str| {
        reward_callbacks::embedded_callbacks()?
            .iter()
            .find(|r| r.quest == pile.quest && r.key.ends_with(key))
            .ok_or_else(|| format!("missing {key}"))
    };
    let start = reward("/rookie-start")?;
    let herbs = reward("/rookie-herbs")?;
    let delivery = reward("/rookie-herbs-delivered")?;
    let [npc, lily, hyacinth] =
        install(w.owner, w.admitted, [&start.npc, &herbs.npc, &delivery.npc]).await?;
    let now = w.h.root.quest_clock_seconds().await?;
    let _clock = w.h.root.scoped_test_quest_clock(now)?;
    eprintln!("POSTGRES_STARTED rookie_guard_from_vascalir");
    assert_eq!(w.track(mission).await?, None);
    assert_eq!(w.use_object(barn, ordinal).await?, UseDisposition::Rejected);
    assert_eq!(carried(w.h, 12724).await?, 0);
    for (id, word) in [(101, "hi"), (102, "mission"), (103, "yes"), (104, "bye")] {
        talk(w.owner, w.admitted, npc, id, word).await?;
    }
    assert_eq!(w.track(mission).await?, Some(1));
    // Approach the barn from the north. The guide marks the ladder
    // without consuming the stone or changing the defence stage.
    let guide = callback("rookie-guide-50313-02-1-02")?;
    let road = at(&guide)?;
    w.stand(tile(road.x, road.y - 1, road.floor)).await?;
    w.step(oteryn_protocol_oteryn::world_spatial::StepDirection::South)
        .await?;
    assert_eq!(w.track(&guide.state_operations[0].track).await?, Some(now));
    assert_eq!(w.track(mission).await?, Some(1));
    let before = xp(w).await?;
    for (i, name) in [(1, "rookie-catapult-2"), (2, "rookie-catapult-3")] {
        w.stand(tile(barn.x + 1, barn.y - 1, barn.floor)).await?;
        if i == 2 {
            w.h.root.advance_test_quest_clock(120)?;
        }
        assert_eq!(
            w.use_object(barn, ordinal).await?,
            UseDisposition::Committed
        );
        assert_eq!(w.track(mission).await?, Some(i + 1));
        assert_eq!(carried(w.h, 12724).await?, 1);
        assert_eq!(w.use_object(barn, ordinal).await?, UseDisposition::Rejected);
        assert_eq!(carried(w.h, 12724).await?, 1);
        let row = callback(name)?;
        let roof = at(&row)?;
        let index = (0..=u8::MAX)
            .find(|&n| w.shows(roof, n) == row.selector.appearance)
            .ok_or("catapult")?;
        super::questpc8_venore_fixtures::arrive_near(w.owner, w.admitted, roof).await?;
        assert_eq!(
            w.use_tool("oteryn:item.tibia.i12724", roof, index).await?,
            UseDisposition::Committed
        );
        assert_eq!(w.track(mission).await?, Some(i + 2));
        assert_eq!(w.track(&row.storage[1].track).await?, Some(1));
        assert_eq!(carried(w.h, 12724).await?, 0);
        assert_eq!(xp(w).await?, before + i * 5);
    }

    w.stand(tile(barn.x + 1, barn.y - 1, barn.floor)).await?;
    talk(w.owner, w.admitted, npc, 105, "hi").await?;
    talk(w.owner, w.admitted, npc, 106, "yes").await?;
    assert_eq!(w.track(mission).await?, Some(5));
    assert_eq!(carried(w.h, 3426).await?, 1);
    let rats = reward("/rookie-rats")?;
    let hunt = &rats.storage[1].track;
    let kills = &rats.storage[2].track;
    talk(w.owner, w.admitted, npc, 107, "no").await?;
    talk(w.owner, w.admitted, npc, 108, "yes").await?;
    // The dialogue may persist the initial value without starting the hunt.
    let unstarted = rats.storage[1].minimum;
    assert_eq!(w.track(hunt).await?.unwrap_or(unstarted), unstarted);
    talk(w.owner, w.admitted, npc, 109, "yes").await?;
    assert_eq!(w.track(hunt).await?, Some(1));
    // The report is no longer eligible, even under a fresh command ID.
    talk_expecting(
        w.owner,
        w.admitted,
        npc,
        110,
        "yes",
        NpcIntentDisposition::Rejected,
    )
    .await?;
    assert_eq!(carried(w.h, 3426).await?, 1);
    assert_eq!(w.track(mission).await?, Some(5));
    talk(w.owner, w.admitted, npc, 111, "bye").await?;
    w.owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .ok_or("native gameplay")?
        .install_companion_policies(&mut *w.owner.runtime.lock().await)
        .map_err(debug)?;
    for n in 1..=5 {
        super::creature_death_fixtures::death(w.owner, w.admitted, "oteryn:creature.rat", 200 + n)
            .await?;
        assert_eq!(w.track(kills).await?, Some(i64::try_from(n)?));
    }
    let before = xp(w).await?;
    talk(w.owner, w.admitted, npc, 114, "hi").await?;
    talk(w.owner, w.admitted, npc, 115, "yes").await?;
    assert_eq!(w.track(hunt).await?, Some(2));
    assert_eq!(carried(w.h, 3273).await?, 1);
    assert_eq!(xp(w).await?, before + 30);
    let brew = &herbs.storage[0].track;
    assert_eq!(w.track(brew).await?, Some(1));
    talk(w.owner, w.admitted, npc, 116, "bye").await?;
    talk(w.owner, w.admitted, lily, 117, "hi").await?;
    talk(w.owner, w.admitted, lily, 118, "mission").await?;
    assert_eq!(w.track(brew).await?, Some(1));
    assert_eq!(carried(w.h, 12671).await?, 0);
    talk(w.owner, w.admitted, lily, 119, "yes").await?;
    assert_eq!(w.track(brew).await?, Some(2));
    assert_eq!(carried(w.h, 12671).await?, 1);
    talk(w.owner, w.admitted, lily, 120, "bye").await?;
    talk(w.owner, w.admitted, hyacinth, 121, "hi").await?;
    talk(w.owner, w.admitted, hyacinth, 122, "herbs").await?;
    assert_eq!(w.track(brew).await?, Some(3));
    assert_eq!(carried(w.h, 12671).await?, 0);
    talk(w.owner, w.admitted, hyacinth, 123, "yes").await?;
    assert_eq!(w.track(brew).await?, Some(4));
    assert_eq!(carried(w.h, 7876).await?, 2);
    talk(w.owner, w.admitted, hyacinth, 124, "yes").await?;
    assert_eq!(w.track(brew).await?, Some(5));
    assert_eq!(carried(w.h, 12669).await?, 1);
    talk(w.owner, w.admitted, hyacinth, 125, "bye").await?;
    talk(w.owner, w.admitted, npc, 126, "hi").await?;
    talk(w.owner, w.admitted, npc, 127, "help").await?;
    assert_eq!(w.track(brew).await?, Some(6));
    talk(w.owner, w.admitted, npc, 128, "yes").await?;
    talk(w.owner, w.admitted, npc, 129, "bye").await?;
    let stone = callback("rookie-grease")?;
    let spider = &stone.storage[0].track;
    assert_eq!(w.track(spider).await?, Some(1));
    let cave = at(&stone)?;
    w.stand(tile(cave.x, cave.y + 1, cave.floor)).await?;
    let rock = (0..=u8::MAX)
        .find(|&n| w.shows(cave, n) == stone.selector.appearance)
        .ok_or("grease rock")?;
    assert_eq!(w.use_object(cave, rock).await?, UseDisposition::Committed);
    assert_eq!(w.track(spider).await?, Some(2));
    // No timed invisibility or capture/reset route is bound to this transition.
    Ok(())
}
