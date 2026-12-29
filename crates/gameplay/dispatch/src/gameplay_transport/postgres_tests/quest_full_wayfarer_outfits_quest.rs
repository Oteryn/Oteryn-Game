//! Start after Wrath's Payback report. Prepare the earlier Spirit quest,
//! level 80, Premium and the two external quest items. NPC travel is shortened.
use super::{
    TestResult,
    classic_quests_fixtures::install,
    fixture::debug,
    full_world_support::journey_quest_line,
    qengine_outfit_stories_fixtures::{
        commit_fixture, earn_level, quantity, select_outfit_capabilities,
    },
    qengine_rewards_fixtures::{counts, wire_conversation, wire_reward},
    qengine_voucher_stories_fixtures::mask,
    source_map_walk_fixtures::{Place, Walk, tile, walk_premium},
};
use crate::gameplay_transport::quest_log::QuestLogLines;
use oteryn_gameplay_quests::quest::{
    QuestComparison, QuestEffect, QuestEffectKind, QuestTransition,
    loader::load_embedded_quest_state,
    log::loader::load_embedded_quest_log,
    reward_callbacks::{self, RewardCallback},
    world_callbacks::{self, Callback},
};
use oteryn_protocol_oteryn::{
    npc_service::NpcIntentDisposition::{Ok as Granted, Rejected},
    world_object::UseDisposition,
};
use std::time::Instant;

fn wardrobe() -> TestResult<&'static Callback> {
    world_callbacks::embedded_callbacks()?
        .iter()
        .find(|c| c.key.ends_with("/l1-wayfarer-wardrobe"))
        .ok_or_else(|| "wardrobe".into())
}

fn reward(name: &str) -> TestResult<&'static RewardCallback> {
    let key = format!("oteryn:quest-reward/{name}");
    reward_callbacks::embedded_callbacks()?
        .iter()
        .find(|c| c.key == key)
        .ok_or_else(|| key.into())
}

#[test]
fn wayfarer_outfits_full_journey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let p = wardrobe()?.selector.position.ok_or("wardrobe position")?;
    let place = Place {
        from: tile(p.x - 2, p.y - 1, p.floor),
        to: tile(p.x + 2, p.y + 3, p.floor),
        start: tile(p.x, p.y + 1, p.floor),
    };
    let result = walk_premium("wayfarer_outfits", place, |w| Box::pin(play(w)));
    eprintln!(
        "POSTGRES_CASE_COMPLETED wayfarer_outfits duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

// Only the two independent parent quests have fixture transitions. Neither
// transition writes the wardrobe, addon or achievement tracks.
async fn prior(w: &mut Walk<'_, '_, '_, '_>, row: &RewardCallback, ordinal: u64) -> TestResult {
    let key = format!("oteryn:quest-transition/wayfarer-prior-{ordinal}");
    let catalogue = w.owner.quest_catalogue.as_ref().ok_or("catalogue")?;
    let mut effects = Vec::new();
    for s in &row.storage {
        let initial = catalogue.track(&s.track).ok_or("parent track")?.initial;
        effects.push(QuestEffect {
            track: s.track.clone(),
            from: QuestComparison::Eq(initial),
            effect: QuestEffectKind::Set(s.set),
        });
    }
    w.owner.quest_catalogue = Some(
        catalogue
            .with_fixture_transition(QuestTransition {
                key: key.clone(),
                quest: row.quest.clone(),
                effects,
                completes: row.completes,
                experience: None,
                world_change: None,
            })
            .map_err(debug)?
            .into(),
    );
    commit_fixture(w.owner, w.admitted, &key, ordinal).await?;
    w.owner
        .refresh_quest_session(w.admitted.game_session_id, false)
        .await;
    Ok(())
}

async fn verify(w: &Walk<'_, '_, '_, '_>, cape: &RewardCallback, addons: u8) -> TestResult {
    mask(w.owner, w.admitted, "oteryn:outfit.wayfarer", addons).await?;
    let (_, line) = journey_quest_line(w.owner, w.admitted, &cape.quest).await?;
    let line = line.ok_or("Wayfarer journal")?;
    assert_eq!(line.completed, addons == 3);
    let names = ["Wayfarer Outfit", "Cape Addon", "Sedge Hat Addon"];
    assert_eq!(line.missions.len(), 1 + addons.count_ones() as usize);
    for (mission, name) in line.missions.iter().zip(names) {
        assert_eq!(mission.name, name);
        assert!(mission.done);
    }
    let achievements: Vec<String> = sqlx::query_scalar(
        "SELECT achievement_key FROM game_account_achievements ORDER BY achievement_key LIMIT 2",
    )
    .fetch_all(&w.h.pool)
    .await?;
    if addons == 3 {
        assert_eq!(achievements, ["oteryn:achievement/peazzekeeper"]);
    } else {
        assert!(achievements.is_empty());
    }
    Ok(())
}

async fn play(w: &mut Walk<'_, '_, '_, '_>) -> TestResult {
    let wardrobe = wardrobe()?;
    let p = wardrobe.selector.position.ok_or("wardrobe position")?;
    let at = tile(p.x, p.y, p.floor);
    let here = tile(p.x, p.y + 1, p.floor);
    let ordinal = (0..=u8::MAX)
        .find(|&n| w.shows(at, n) == wardrobe.selector.appearance)
        .ok_or("native wardrobe")?;
    let izsh = reward("wrath-city/izsh-confirm")?;
    let cape = reward("l1-wayfarer-cape")?;
    let hat = reward("l1-wayfarer-hat")?;
    let state = load_embedded_quest_state("content-1").map_err(debug)?;
    let log = load_embedded_quest_log(&state)?.content;
    w.owner.quest_log_content = Some(QuestLogLines::new(log).ok_or("journal bounds")?);
    select_outfit_capabilities(w.owner, w.admitted)?;
    earn_level(w.owner, w.admitted, w.owner.character, 80).await?;
    prior(w, reward("chosen/wrath/payback-report")?, 9800).await?;
    let before = counts(w.h).await?;
    assert_eq!(w.use_object(at, ordinal).await?, UseDisposition::Rejected);
    assert_eq!(counts(w.h).await?, before);
    assert_eq!(w.track(&wardrobe.storage[0].track).await?, None);
    let [magistrate, crone] = install(w.owner, w.admitted, [&izsh.npc, &cape.npc]).await?;
    assert_eq!(
        wire_conversation(
            w.owner,
            w.admitted,
            magistrate,
            izsh,
            false,
            vec!["hi", "mission", "yes"]
        )
        .await?
        .0,
        Granted
    );
    assert_eq!(w.track(&wardrobe.storage[0].track).await?, Some(0));
    assert!(
        journey_quest_line(w.owner, w.admitted, &cape.quest)
            .await?
            .1
            .is_none()
    );
    assert_eq!(w.use_object(at, ordinal).await?, UseDisposition::Committed);
    for s in &wardrobe.storage {
        assert_eq!(w.track(&s.track).await?, Some(s.set));
    }
    verify(w, cape, 0).await?;
    prior(w, reward("l6-spirit-confession")?, 9801).await?;
    for (row, item, addons) in [
        (cape, "oteryn:item.tibia.i11701", 1),
        (hat, "oteryn:item.tibia.i11700", 3),
    ] {
        assert_eq!(row.take.len(), 1);
        assert_eq!((row.take[0].item.as_str(), row.take[0].count), (item, 1));
        w.give(item, here).await?;
        assert_eq!(quantity(w.h, item).await?, 1);
        if addons == 1 {
            let premium = w.owner.premium_coordinator.take();
            let refused = wire_reward(w.owner, w.admitted, crone, row, false).await?;
            w.owner.premium_coordinator = premium;
            assert_eq!(refused.0, Rejected);
            assert_eq!(quantity(w.h, item).await?, 1);
            verify(w, cape, 0).await?;
        }
        assert_eq!(
            wire_reward(w.owner, w.admitted, crone, row, true).await?.0,
            Granted
        );
        assert_eq!(quantity(w.h, item).await?, 0);
        assert_eq!(w.track(&row.storage[0].track).await?, Some(1));
        verify(w, cape, addons).await?;
    }
    let item = &hat.take[0].item;
    w.give(item, here).await?;
    let before = counts(w.h).await?;
    assert_eq!(
        wire_reward(w.owner, w.admitted, crone, hat, false).await?.0,
        Rejected
    );
    assert_eq!(counts(w.h).await?, before);
    assert_eq!(quantity(w.h, item).await?, 1);
    verify(w, cape, 3).await
}
