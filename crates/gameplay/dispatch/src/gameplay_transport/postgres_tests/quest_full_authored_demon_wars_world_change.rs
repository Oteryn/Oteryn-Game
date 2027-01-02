//! Prepare Premium, an active world day and travel between the Priestess and tower.
//! The trial ends at the report. The separate Nemesis award counts all Prince deaths.
use super::fixture::{Harness, debug};
use super::qengine_kill_stories_fixtures::{death, exercise, move_actor};
use super::quest_world_callbacks_fixtures::scenario::quest_npc_scenario;
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use crate::durability::world_event::changes::counters::{CounterKind, Credit, bindings};
use crate::foundation::MovementLocalPosition;
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use std::time::Instant;

const NAME: &str = "demon_wars_trial_and_shaburak_nemesis";

#[test]
fn demon_wars_trial_and_shaburak_nemesis() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result = super::scenario_thread::run_with_stack(NAME, 256 << 20, || {
        let placements: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../../../content/world/npc-placements/placements-00000-00055.json"
        ))?;
        let priestess = placements["records"]
            .as_array()
            .ok_or("placements")?
            .iter()
            .map(|row| &row["declaration"])
            .find(|row| row["npc"] == "oteryn:npc.a_dark_priestess")
            .ok_or("Dark Priestess")?;
        let mut start: Position = serde_json::from_value(priestess["cell"].clone())?;
        start.floor = -start.floor;
        quest_npc_scenario(start, None, true, 16, |owner, admitted, h| {
            Box::pin(play(owner, admitted, h))
        })
    });
    eprintln!(
        "POSTGRES_CASE_COMPLETED {NAME} duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

async fn play(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    let epoch = 1;
    super::world_journey_day::publish(h, admitted.world_id, epoch).await?;
    owner.reset_epoch = epoch;
    let day = h
        .root
        .world_changes(admitted.world_id, epoch)
        .await?
        .ok_or("world day")?;
    owner
        .runtime
        .lock()
        .await
        .install_world_change_cycles(
            epoch,
            day.counter_cycles()
                .map(|(key, generation)| (key.to_owned(), generation))
                .collect(),
        )
        .map_err(debug)?;

    // Reuse the wire briefing, premature report, out-of-order Prince, 20+1+1
    // native counters, successful report, refused replay and single receipt.
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    Box::pin(exercise(
        owner,
        admitted,
        h,
        &authority,
        "qengine-rewards-l12-demon-wars-story",
    ))
    .await?;

    let rules = bindings()?;
    let kind = CounterKind::DemonWars;
    let prince = rules.definitions[kind.index()]
        .sources
        .iter()
        .find(|s| s.creature == "oteryn:creature.shaburak_prince")
        .ok_or("Prince credit")?;
    let reward = rules
        .personal_kill_reward(kind, Credit::Kill(prince.lane))
        .ok_or("Prince reward")?;
    assert_eq!(reward.achievement, "oteryn:achievement/shaburak_nemesis");
    assert_eq!(reward.goal, 100);
    let spawn = rules
        .spawn_rules
        .iter()
        .find(|r| {
            r.kind == kind
                && r.stages
                    .iter()
                    .flatten()
                    .any(|target| target == &prince.creature)
        })
        .ok_or("Prince spawn")?;
    let [x, _, y, _, floor, _] = spawn.area;
    let actor = admitted.runtime_actor.ok_or("player")?;
    let tower = MovementLocalPosition {
        x: x - 1,
        y,
        floor: i16::try_from(floor)?,
    };
    move_actor(owner, actor, tower).await?;

    // Even the early Prince counts for Nemesis, independently of trial order.
    for kills in 2..=reward.goal + 1 {
        // Lure the second half one square north. The fixture has no background
        // decay worker and a single ground stack fills after 64 corpses.
        if kills == reward.goal / 2 + 1 {
            move_actor(owner, actor, MovementLocalPosition { y: y - 1, ..tower }).await?;
        }
        if kills > 2 {
            death(owner, admitted, &prince.creature, 23000 + u64::from(kills)).await?;
        }
        let (progress, awards, opposing): (i64, i64, i64) = sqlx::query_as(
            "SELECT progress,
                (SELECT count(*) FROM game_account_achievements WHERE achievement_key=$1),
                (SELECT count(*) FROM game_account_achievements WHERE achievement_key=$2)
             FROM game_character_achievement_progress WHERE achievement_key=$1",
        )
        .bind(&reward.achievement)
        .bind("oteryn:achievement/askarak_nemesis")
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(progress, i64::from(kills.min(reward.goal)));
        assert_eq!(awards, i64::from(kills >= reward.goal));
        assert_eq!(opposing, 0);
    }
    Ok(())
}
