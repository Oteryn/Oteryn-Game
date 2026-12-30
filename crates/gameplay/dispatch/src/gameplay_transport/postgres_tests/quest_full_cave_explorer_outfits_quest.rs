//! Earn the entire Spike balance through the lower hunt. Only the player's level,
//! Premium, travel, carried coins, encounter actors and elapsed time are arranged.
//! Two cases share the hundred daily hunts: the second one starts from the balance
//! that the first one earns, and ends with the three purchases.
use super::fixture::{Harness, debug};
use super::qengine_rewards_fixtures::talk;
use super::qengine_voucher_stories_fixtures as items;
use super::quest_world_callbacks_fixtures::{local, scenario::quest_npc_scenario};
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_quests::quest::{
    kill_objectives::party_hunt,
    reward_callbacks::{self, RewardCallback, StateCondition, StateMutation},
    world_callbacks::Position,
};
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition::{Ok as Accepted, Rejected};
use std::time::Instant;

const HALF: i64 = 50;

fn contact(key: &str) -> TestResult<Position> {
    let placements: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/world/npc-placements/placements-00000-00055.json"
    )))?;
    let mut cells = placements["records"]
        .as_array()
        .ok_or("placements")?
        .iter()
        .map(|r| &r["declaration"])
        .filter(|r| r["npc"] == key);
    let mut at: Position =
        serde_json::from_value(cells.next().ok_or("Spike contact")?["cell"].clone())?;
    assert!(cells.next().is_none());
    at.floor = -at.floor;
    Ok(at)
}

fn callback<'a>(rows: &'a [RewardCallback], suffix: &str) -> TestResult<&'a RewardCallback> {
    let key = format!("oteryn:quest-reward/l12-{suffix}");
    rows.iter().find(|r| r.key == key).ok_or_else(|| key.into())
}

#[test]
fn cave_explorer_outfits_first_half_of_the_fame() -> TestResult {
    run::<0>("cave_explorer_outfits_first_half_of_the_fame")
}

#[test]
fn cave_explorer_outfits_journey() -> TestResult {
    run::<HALF>("cave_explorer_outfits_journey")
}

fn run<const EARNED: i64>(name: &'static str) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result =
        super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(name, 256 << 20, || {
            let rows = reward_callbacks::load()?;
            let accept = callback(&rows, "spike-lower-accept")?;
            quest_npc_scenario(
                contact(&accept.npc)?,
                accept.minimum_level,
                true,
                16,
                |owner, a, h| Box::pin(journey(owner, a, h, EARNED)),
            )
        });
    eprintln!(
        "POSTGRES_CASE_COMPLETED {name} duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

async fn track(h: &Harness, key: &str) -> TestResult<i64> {
    Ok(
        sqlx::query_scalar("SELECT value FROM game_character_quest_tracks WHERE track_key=$1")
            .bind(key)
            .fetch_optional(&h.pool)
            .await?
            .unwrap_or(0),
    )
}

async fn journey(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    h: &Harness,
    earned: i64,
) -> TestResult {
    let rows = reward_callbacks::load()?;
    let accept = callback(&rows, "spike-lower-accept")?;
    let report = callback(&rows, "spike-lower-report")?;
    let purchases = [
        ("basic", callback(&rows, "cave-explorer-base")?),
        ("first", callback(&rows, "cave-explorer-first")?),
        ("second", callback(&rows, "cave-explorer-second")?),
    ];
    let base = purchases[0].1;
    let achievement = &purchases[2].1.achievement_progress[0];
    let hunt = party_hunt("oteryn:quest-transition/spike/lower/kill").ok_or("lower hunt")?;
    let (kills, maximum) = hunt.counter.ok_or("hunt counter")?;
    let stamp = &accept.state_ops[0];
    let StateCondition::ElapsedAtLeast { seconds } = stamp.from else {
        return Err("daily interval".into());
    };
    let fame = &report.state_ops[1].track;
    // Fandom lists one shared fame requirement. Only the gold is spent.
    const REQUIRED_FAME: i64 = 100;
    for (_, row) in purchases {
        let gate = &row.participants[0].state_ops[0];
        assert_eq!(&gate.track, fame);
        let StateCondition::Between { minimum, .. } = gate.from else {
            return Err("fame threshold".into());
        };
        assert_eq!(minimum, REQUIRED_FAME);
        assert_eq!(gate.effect, StateMutation::Add { value: 0 });
    }

    super::qd_world_fixtures::select_talk_capabilities(owner, a, &[3, 4, 6, 11, 15, 18, 25])?;
    let destination = contact(&base.npc)?;
    let [hunter, commander] = super::classic_quests_fixtures::install_positions(
        owner,
        a,
        [&accept.npc, &base.npc],
        [contact(&accept.npc)?, destination],
    )
    .await?;
    owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .ok_or("native gameplay")?
        .install_companion_policies(&mut *owner.runtime.lock().await)
        .map_err(debug)?;
    let mut command = 100_u64;
    macro_rules! say {
        ($npc:expr, $word:expr, $expected:expr) => {{
            command += 1;
            assert_eq!(
                talk(owner, a, $npc, command, $word).await?,
                $expected,
                "command {command}: {}",
                $word
            );
        }};
    }
    if earned > 0 {
        super::qengine_outfit_stories_fixtures::seed_quest_prerequisites(
            h,
            owner,
            a,
            &[(fame.clone(), earned)],
            106,
        )
        .await?;
        owner.refresh_quest_session(a.game_session_id, false).await;
    }
    assert_eq!(track(h, fame).await?, earned);
    let first = earned + 1;
    let last = if earned == 0 { HALF } else { REQUIRED_FAME };
    for day in first..=last {
        if day > first {
            super::classic_quests_fixtures::age_quest_track(h, &stamp.track, i64::from(seconds))
                .await?;
            owner.refresh_quest_session(a.game_session_id, false).await;
        }
        say!(hunter, "hi", Accepted);
        say!(hunter, "kill", Accepted);
        say!(hunter, "yes", Accepted);
        assert_eq!(track(h, hunt.phase_track).await?, hunt.phase_before);
        for n in 1..=maximum {
            command += 1;
            super::creature_death_fixtures::death(owner, a, hunt.creature, command).await?;
            assert_eq!(track(h, kills).await?, n, "hunt {day}");
        }
        // A full daily hunt elapses between reports. Retire the bodies before
        // another day's drillworms would occupy the same ground stack.
        let bodies: Vec<_> = owner
            .runtime
            .lock()
            .await
            .visible_corpses()
            .into_iter()
            .map(|body| body.item.item_instance_id)
            .collect();
        super::corpse_decay_fixtures::retire_hunted_corpses(owner, h, &bodies).await?;
        say!(hunter, "report", Accepted);
        let before = h.root.read_quest_clock().await?;
        say!(hunter, "kill", Accepted);
        let after = h.root.read_quest_clock().await?;
        assert_eq!(track(h, fame).await?, day);
        assert_eq!(track(h, hunt.phase_track).await?, 0);
        assert_eq!(track(h, kills).await?, 0);
        let reported_at = track(h, &stamp.track).await?;
        assert!((before..=after).contains(&reported_at));
        if day == first {
            say!(hunter, "kill", Rejected);
        }
        say!(hunter, "bye", Accepted);
        if day % HALF == 0 {
            eprintln!("Spike reports completed: {day}");
        }
    }
    if last < REQUIRED_FAME {
        return Ok(());
    }
    super::qengine_kill_stories_fixtures::move_actor(
        owner,
        a.runtime_actor.ok_or("actor")?,
        local(Position {
            x: destination.x - 1,
            ..destination
        }),
    )
    .await?;
    // Carry one crystal coin and check all change in platinum coins.
    items::mint(owner, a, 3043, 1, &mut 30_000).await?;
    say!(commander, "hi", Accepted);
    say!(commander, "reward", Accepted);
    say!(commander, "worthy", Accepted);
    say!(commander, "first", Rejected);
    assert_eq!(track(h, fame).await?, REQUIRED_FAME);
    let mut gold = 10_000_i64;
    let mut mask = 0;
    for (index, (word, row)) in purchases.into_iter().enumerate() {
        say!(commander, "worthy", Accepted);
        say!(commander, word, Accepted);
        say!(commander, "yes", Accepted);
        if index == 0 {
            say!(commander, "worthy", Accepted);
            say!(commander, "basic", Rejected);
        }
        gold -= i64::try_from(row.fee.as_ref().ok_or("fee")?.gold)?;
        assert_eq!(track(h, fame).await?, REQUIRED_FAME);
        assert_eq!(items::quantity(h, 3043).await?, 0);
        assert_eq!(items::quantity(h, 3035).await? * 100, gold);
        let outfit = row.outfit.as_ref().ok_or("outfit")?;
        mask |= outfit.addons;
        items::mask(owner, a, &outfit.outfit, mask).await?;
        let achieved: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_account_achievements WHERE achievement_key=$1",
        )
        .bind(&achievement.key)
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(achieved, i64::from(index == 2));
    }
    assert_eq!(mask, 3);
    assert_eq!(gold, 4_000);
    let progress: i64 = sqlx::query_scalar(
        "SELECT progress FROM game_character_achievement_progress WHERE achievement_key=$1",
    )
    .bind(&achievement.key)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(progress, i64::from(achievement.target));
    Ok(())
}
