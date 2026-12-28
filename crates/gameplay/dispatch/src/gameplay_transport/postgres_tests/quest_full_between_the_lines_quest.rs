//! Between the Lines, through the last playable checkpoint before Inkwing.
//! Fandom 108521, Pen and Sword. No boss or quest progress is seeded.
use super::TestResult;
use super::classic_quests_fixtures::install_positions;
use super::qengine_rewards_fixtures::{wire_conversation, wire_reward};
use super::source_map_walk_fixtures::{Place, Walk, tile, walk_premium};
use oteryn_gameplay_quests::quest::{
    reward_callbacks::{self, RewardCallback},
    source_deaths,
    world_callbacks::{self, Position},
};
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;
use oteryn_protocol_oteryn::world_spatial::StepDirection;
use std::time::Instant;

struct Investigation {
    accept: &'static RewardCallback,
    phillip: Position,
    trace: Position,
    checkpoint: &'static str,
}

fn investigation() -> TestResult<Investigation> {
    let accept = reward_callbacks::embedded_callbacks()?
        .iter()
        .find(|row| row.key.ends_with("/between-the-lines-phillip-accept"))
        .ok_or("Phillip's investigation")?;
    let placement =
        super::npc_placement_fixtures::published(&accept.npc)?.ok_or("published Phillip")?;
    let mut phillip: Position = serde_json::from_value(placement["cell"].clone())?;
    phillip.floor = -phillip.floor;
    let ink = world_callbacks::embedded_callbacks()?
        .iter()
        .find(|row| row.quest == accept.quest && row.key.ends_with("/between-the-lines-ink-trace"))
        .ok_or("ink trail")?;
    assert_eq!(ink.storage[0].track, accept.storage[0].track);
    Ok(Investigation {
        accept,
        phillip,
        trace: ink.selector.position.ok_or("first trace")?,
        checkpoint: &ink.storage[1].track,
    })
}

#[test]
fn phillip_to_ink_trace() -> TestResult {
    if std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL").is_err() {
        return Ok(());
    }
    let started = Instant::now();
    let Investigation { phillip, trace, .. } = investigation()?;
    let place = Place {
        from: tile(phillip.x - 1, trace.y - 1, trace.floor),
        to: tile(trace.x + 1, phillip.y + 1, phillip.floor),
        start: tile(phillip.x, phillip.y + 1, phillip.floor),
    };
    let result = walk_premium("phillip_to_ink_trace", place, |walk| Box::pin(play(walk)));
    eprintln!(
        "POSTGRES_CASE_COMPLETED phillip_to_ink_trace duration={:?} success={}",
        started.elapsed(),
        result.is_ok()
    );
    result
}

async fn play(walk: &mut Walk<'_, '_, '_, '_>) -> TestResult {
    let Investigation {
        accept,
        phillip,
        trace,
        checkpoint,
    } = investigation()?;
    let phase = &accept.storage[0].track;
    let defeat = source_deaths::rule("oteryn:quest-transition/between-the-lines/inkwing-defeat")
        .ok_or("Inkwing defeat")?;
    let kill = &defeat
        .effects
        .iter()
        .find(|effect| effect.track != *phase && effect.track != checkpoint)
        .ok_or("Inkwing credit")?
        .track;
    super::qd_world_fixtures::select_talk_capabilities(walk.owner, walk.admitted, &[3, 25])?;
    let [npc] = install_positions(walk.owner, walk.admitted, [&accept.npc], [phillip]).await?;
    let (low, _, _) = wire_reward(walk.owner, walk.admitted, npc, accept, false).await?;
    assert_eq!(low, NpcIntentDisposition::Rejected);
    assert_eq!(walk.track(phase).await?, None);

    let level = accept.minimum_level.ok_or("investigation level")?;
    super::qengine_outfit_stories_fixtures::earn_level(
        walk.owner,
        walk.admitted,
        walk.owner.character,
        level,
    )
    .await?;
    let (accepted, _, _) = wire_reward(walk.owner, walk.admitted, npc, accept, false).await?;
    assert_eq!(accepted, NpcIntentDisposition::Ok);
    assert_eq!(walk.track(phase).await?, Some(1));
    assert_eq!(walk.track(checkpoint).await?, None);

    // The offer itself closes after acceptance. Repeating the confirmation cannot restart it.
    let (again, _, _) = wire_conversation(
        walk.owner,
        walk.admitted,
        npc,
        accept,
        false,
        vec![&accept.keywords[0]],
    )
    .await?;
    assert_eq!(again, NpcIntentDisposition::Rejected);
    assert_eq!(walk.track(phase).await?, Some(1));

    let receipts: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_character_quest_receipts WHERE transition_key=$1",
    )
    .bind(&accept.key)
    .fetch_one(&walk.h.pool)
    .await?;
    assert_eq!(receipts, 1);

    walk.stand(tile(trace.x - 1, trace.y, trace.floor)).await?;
    walk.step(StepDirection::East).await?;
    assert!(walk.is_at(tile(trace.x, trace.y, trace.floor)).await?);
    assert_eq!(walk.track(phase).await?, Some(1));
    assert_eq!(walk.track(checkpoint).await?, Some(1));
    assert_eq!(walk.track(kill).await?, None);

    // Finding ink alone must not unlock Wyrdin's request for the three pages.
    let report = reward_callbacks::embedded_callbacks()?
        .iter()
        .find(|row| {
            row.quest == accept.quest && row.key.ends_with("/between-the-lines-phillip-report")
        })
        .ok_or("Phillip's report")?;
    assert_eq!(report.npc, accept.npc);
    assert_eq!(&report.storage[0].track, kill);
    let academy = &report.storage[1].track;
    walk.stand(tile(phillip.x, phillip.y + 1, phillip.floor))
        .await?;
    let (early, _, _) = wire_conversation(
        walk.owner,
        walk.admitted,
        npc,
        report,
        false,
        vec!["hi", &report.keywords[0]],
    )
    .await?;
    assert_eq!(early, NpcIntentDisposition::Rejected);
    assert_eq!(walk.track(academy).await?, None);
    assert_eq!(walk.track(kill).await?, None);
    assert_eq!(walk.track(checkpoint).await?, Some(1));
    eprintln!(
        "POSTGRES_ASSERTED {} accepted, ink found, Inkwing undefeated",
        accept.quest
    );
    Ok(())
}
