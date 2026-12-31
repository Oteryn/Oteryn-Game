//! Dream Scar slice. Prepare Premium, level and the approach to the lower portal.
//! Supply the champions to the production death queue, bypassing the parent
//! quest's arena schedule. No ward stones, wins or reward claims are seeded.
use super::{
    TestResult,
    classic_quests_fixtures::{install, talk},
    creature_death_fixtures::death,
    fixture::debug,
    qengine_outfit_stories_fixtures::earn_level,
    source_map_walk_fixtures::{Place, Walk, tile, walk_premium},
};
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_quests::quest::world_callbacks::{Callback, embedded_callbacks};
use oteryn_protocol_oteryn::world_spatial::StepDirection;
use std::time::Instant;

fn portal() -> TestResult<&'static Callback> {
    embedded_callbacks()?
        .iter()
        .find(|row| row.key == "oteryn:quest-callback/dream-courts/nightmare-portal")
        .ok_or_else(|| "Nightmare portal".into())
}

#[test]
fn five_arena_wins_unlock_the_nightmare_portal() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    drop(admin);
    let started = Instant::now();
    let p = portal()?.selector.position.ok_or("portal position")?;
    // Compile the whole B3 region. Only the spawn needs a clean source
    // stack. The portal and landing have provisional decorative overlays,
    // so verify their actual movement and collision through STEP below.
    let start = tile(p.x, p.y + 2, p.floor);
    let place = Place {
        from: start,
        to: start,
        start,
    };
    let result = walk_premium("dream-scar", place, |walk| Box::pin(win_access(walk)));
    eprintln!(
        "POSTGRES_CASE_COMPLETED dream-scar duration={:?} success={}",
        started.elapsed(),
        result.is_ok()
    );
    result
}

// Place both Winter Court speakers by the player to skip travel between
// the court and the arena. Neither conversation seeds quest progress.
async fn winter_allegiance(walk: &mut Walk<'_, '_, '_, '_>) -> TestResult {
    let callbacks = oteryn_gameplay_quests::quest::reward_callbacks::embedded_callbacks()?;
    let oath = callbacks
        .iter()
        .find(|row| row.key == "oteryn:quest-reward/dream-courts-join-winter")
        .ok_or("winter oath")?;
    let join = callbacks
        .iter()
        .find(|row| row.key == "oteryn:quest-reward/dream-courts/farhilorn-yes")
        .ok_or("arena permission")?;
    let [permission] = join.storage.as_slice() else {
        return Err("expected one arena permission".into());
    };
    let [undal, farhilorn] = install(walk.owner, walk.admitted, [&oath.npc, &join.npc]).await?;
    for (id, text) in [
        (87001, "hi"),
        (87002, "talk"),
        (87003, "task"),
        (87004, "bye"),
    ] {
        talk(walk.owner, walk.admitted, undal, id, text).await?;
    }
    for (id, text) in [
        (87005, "hi"),
        (87006, "fight"),
        (87007, "no"),
        (87008, "fight"),
    ] {
        talk(walk.owner, walk.admitted, farhilorn, id, text).await?;
    }
    assert_eq!(
        walk.track(&permission.track).await?.unwrap_or_default(),
        permission.minimum
    );
    talk(walk.owner, walk.admitted, farhilorn, 87009, "yes").await?;
    assert_eq!(walk.track(&permission.track).await?, Some(permission.set));
    Ok(())
}

async fn win_access(walk: &mut Walk<'_, '_, '_, '_>) -> TestResult {
    let gate = portal()?;
    let p = gate.selector.position.ok_or("portal position")?;
    let destination = gate.teleport.ok_or("portal destination")?;
    let [wins] = gate.storage.as_slice() else {
        return Err("expected one Dream Scar win counter".into());
    };
    let bindings: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../content/quests/native-death-bindings/r4_dream_courts.json"
    ))?;
    assert_eq!(bindings["quest"], gate.quest);
    let rules = bindings["rules"].as_array().ok_or("death rules")?;
    earn_level(
        walk.owner,
        walk.admitted,
        walk.owner.character,
        gate.minimum_level.ok_or("level")?,
    )
    .await?;
    walk.owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .ok_or("native gameplay")?
        .install_companion_policies(&mut *walk.owner.runtime.lock().await)
        .map_err(debug)?;
    Box::pin(winter_allegiance(walk)).await?;
    assert_eq!(walk.track(&wins.track).await?, None);
    walk.step(StepDirection::North).await?;
    assert!(walk.is_at(tile(p.x, p.y + 1, p.floor)).await?);

    // Fandom, The Dream Courts Quest/Spoiler, The Dream Scar. The death
    // fixture records each kill twice and drains twice. Each pair must
    // produce exactly one durable win, including the portal-unlocking win.
    let order = [
        "plagueroot",
        "malofur_mangrinder",
        "maxxenius",
        "alptramun",
        "izcandar_the_banished",
    ];
    assert_eq!(wins.minimum, i64::try_from(order.len())?);
    // Crystal creaturescripts_dream_courts_death.lua:88-99 includes a
    // pre-kill count of five. A subsequent victory cannot exceed six.
    let variants = ["izcandar_champion_of_summer", "izcandar_champion_of_winter"];
    assert_eq!(wins.maximum, wins.minimum + 1);
    for (i, name) in order.into_iter().chain(variants).enumerate() {
        let before = i64::try_from(i)?;
        if before + 1 == wins.minimum {
            walk.step(StepDirection::North).await?;
            assert!(
                walk.is_at(tile(p.x, p.y + 1, p.floor)).await?,
                "four wins must bounce"
            );
            assert_eq!(walk.track(&wins.track).await?, Some(before));
        }
        let key = format!("oteryn:creature.{name}");
        let rule = rules
            .iter()
            .find(|rule| rule["creature"] == key)
            .ok_or("champion binding")?;
        assert_eq!(rule["effects"][0]["track"], wins.track);
        let creature = rule["creature"].as_str().ok_or("creature key")?;
        death(
            walk.owner,
            walk.admitted,
            creature,
            88001 + u64::try_from(i)?,
        )
        .await?;
        let expected = (before + 1).min(wins.maximum);
        assert_eq!(walk.track(&wins.track).await?, Some(expected), "{name}");
        if expected >= wins.minimum {
            walk.owner
                .refresh_quest_session(walk.admitted.game_session_id, false)
                .await;
            walk.step(StepDirection::North).await?;
            assert!(
                walk.is_at(tile(destination.x, destination.y, destination.floor))
                    .await?
            );
            assert_eq!(
                walk.track(&wins.track).await?,
                Some(expected),
                "passage preserves wins"
            );
            if i + 1 < order.len() + variants.len() {
                walk.stand(tile(p.x, p.y + 1, p.floor)).await?;
            }
        }
    }
    Ok(())
}
