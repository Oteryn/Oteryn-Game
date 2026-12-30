use super::super::{classic_quests_fixtures, questpc7_native_deaths_fixtures};
use super::*;
use crate::foundation::ExactActorRef;

async fn advance(owner: &mut ComposedFreshAdmission<'_, '_, '_>, micros: u64) -> TestResult {
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(std::time::Duration::from_micros(micros))
        .ok_or("trial clock")?;
    owner.drain_quest_encounter_deadlines().await;
    Ok(())
}

async fn wave(owner: &mut ComposedFreshAdmission<'_, '_, '_>, group: &str) -> TestResult {
    let due = owner
        .states
        .quest_callbacks
        .shared_trials
        .lock()
        .map_err(|_| "registry")?
        .groups
        .get(group)
        .and_then(|g| g.run.as_ref())
        .ok_or("trial")?
        .due;
    advance(owner, due.saturating_sub(owner.owner_now().get())).await
}

async fn live(owner: &ComposedFreshAdmission<'_, '_, '_>, key: &str) -> Vec<ExactActorRef> {
    owner
        .runtime
        .lock()
        .await
        .live_creatures_with_key(|k| k == key)
}

async fn kill(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    a: &AdmittedSession,
    key: &str,
    id: u64,
) -> TestResult {
    let target = live(owner, key)
        .await
        .into_iter()
        .next()
        .ok_or_else(|| format!("missing {key}"))?;
    questpc7_native_deaths_fixtures::publish_creature_death(owner, a, target, id, key).await?;
    Ok(())
}

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    callbacks: &[Callback],
) -> TestResult {
    use oteryn_protocol_oteryn::world_object::{UseDisposition, decode_use_result};
    let mut command = 21000;
    let row = |suffix: &str| {
        callbacks
            .iter()
            .find(|r| r.key.ends_with(suffix))
            .ok_or("chamber callback")
    };
    let Some(SharedTrial::Entry { group, trial }) =
        &row("hero-shared-deep-entry")?.effects.shared_trial
    else {
        return Err("deep".into());
    };
    for w in trial.waves.iter().take_while(|w| w.required == 0) {
        wave(owner, group).await?;
        for monster in &w.monsters {
            for _ in live(owner, &monster.creature).await {
                kill(owner, a, &monster.creature, command).await?;
                command += 1;
            }
        }
    }
    wave(owner, group).await?;
    let tentacles = "oteryn:creature.tentacle_of_the_deep_terror";
    let boss = "oteryn:creature.deep_terror";
    let first = live(owner, tentacles).await;
    assert_eq!(
        first.len(),
        4,
        "after {command} wave kills, owner time {}",
        owner.owner_now().get()
    );
    kill(owner, a, tentacles, 22000).await?;
    advance(owner, 300_000).await?;
    advance(owner, 9_000_000).await?;
    assert_eq!(live(owner, tentacles).await.len(), 3);
    assert!(live(owner, boss).await.is_empty());
    advance(owner, 1_000_000).await?;
    let restored = live(owner, tentacles).await;
    assert_eq!(
        restored.len(),
        4,
        "a missed window restores the dead tentacle"
    );
    assert_ne!(first, restored);
    for i in 1..=4 {
        kill(owner, a, tentacles, 22000 + i).await?;
    }
    advance(owner, 300_000).await?;
    wave(owner, group).await?;
    assert_eq!(live(owner, boss).await.len(), 1);
    advance(owner, 10_000_000).await?;
    assert!(live(owner, tentacles).await.is_empty());
    kill(owner, a, boss, 22005).await?;
    advance(owner, 300_000).await?;
    let exit = row("hero-shared-deep-exit")?;
    let arrived = enter_shared(owner, a, exit.selector.position.ok_or("exit")?)
        .await?
        .position();
    assert_eq!(arrived.x, i32::from(exit.teleport.ok_or("transfer")?.x));
    let next = row("hero-shared-horror-exit")?.teleport.ok_or("arrival")?;
    let [pipe, third] = classic_quests_fixtures::install_with_offsets(
        owner,
        a,
        ["oteryn:npc.strange_pipe_1", "oteryn:npc.strange_pipe_2"],
        Some([
            (0, 1),
            (
                i32::from(next.x) - arrived.x,
                i32::from(next.y) - arrived.y + 1,
            ),
        ]),
    )
    .await?;
    classic_quests_fixtures::talk(owner, a, pipe, 22006, "hi").await?;
    classic_quests_fixtures::talk(owner, a, pipe, 22007, "bye").await?;
    owner.refresh_quest_session(a.game_session_id, false).await;
    exercise_shared(owner, a, callbacks, "hero-shared-horror-entry").await?;
    let Some(SharedTrial::Entry { group, trial }) =
        &row("hero-shared-horror-entry")?.effects.shared_trial
    else {
        return Err("horror".into());
    };
    for w in trial.waves.iter().take_while(|w| w.required == 0) {
        wave(owner, group).await?;
        for monster in &w.monsters {
            for _ in live(owner, &monster.creature).await {
                kill(owner, a, &monster.creature, command).await?;
                command += 1;
            }
        }
    }
    wave(owner, group).await?;
    let mut id = 22100;
    for pair in trial
        .waves
        .iter()
        .filter(|w| w.required > 0)
        .collect::<Vec<_>>()
        .windows(2)
    {
        let parent = &pair[0].monsters[0].creature;
        let child = &pair[1].monsters[0].creature;
        for n in 1..=pair[0].required {
            kill(owner, a, parent, id).await?;
            id += 1;
            advance(owner, 300_000).await?;
            advance(owner, 300_000).await?;
            assert_eq!(
                live(owner, child).await.len(),
                n * 2,
                "each {parent} death splits once into {child}, command {id}"
            );
        }
    }
    let last = trial.waves.last().ok_or("final wave")?;
    for _ in 0..last.required {
        kill(owner, a, &last.monsters[0].creature, id).await?;
        id += 1;
    }
    advance(owner, 300_000).await?;
    let exit = row("hero-shared-horror-exit")?;
    let arrived = enter_shared(owner, a, exit.selector.position.ok_or("exit")?)
        .await?
        .position();
    assert_eq!(arrived.x, i32::from(exit.teleport.ok_or("transfer")?.x));
    classic_quests_fixtures::talk(owner, a, third, 23000, "hi").await?;
    classic_quests_fixtures::talk(owner, a, third, 23001, "bye").await?;
    owner.refresh_quest_session(a.game_session_id, false).await;
    exercise_shared(owner, a, callbacks, "hero-shared-lava-entry").await?;
    let Some(SharedTrial::Entry { group, trial }) =
        &row("hero-shared-lava-entry")?.effects.shared_trial
    else {
        return Err("lava trial".into());
    };
    let mut command = 23002;
    for round in &trial.waves {
        wave(owner, group).await?;
        for monster in round.monsters.iter().take(round.required) {
            kill(owner, a, &monster.creature, command).await?;
            command += 1;
        }
        advance(owner, 300_000).await?;
    }
    let exit = row("hero-shared-lava-exit")?;
    let track = &exit.storage[0].track;
    advance(owner, 25_000_000).await?;
    assert_eq!(
        value(owner, a, track).await?,
        1,
        "no premature automatic exit"
    );
    advance(owner, 5_000_000).await?;
    let actor = a.runtime_actor.ok_or("actor")?;
    let arrived = owner
        .runtime
        .lock()
        .await
        .read_actor_position(actor)
        .map_err(debug)?;
    let destination = exit.teleport.ok_or("lava exit")?;
    assert_eq!(
        (arrived.position().x, arrived.position().y),
        (i32::from(destination.x), i32::from(destination.y)),
        "automatic transfer"
    );
    assert_eq!(value(owner, a, track).await?, 2);
    advance(owner, 30_000_000).await?;
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .read_actor_position(actor)
            .map_err(debug)?,
        arrived,
        "repeat cannot transfer twice"
    );
    assert_eq!(value(owner, a, track).await?, 2);
    let reward = row("hero-shared-reward")?;
    let at = reward.selector.position.ok_or("reward position")?;
    place(owner, a, Position { x: at.x - 1, ..at }).await?;
    let appearance = reward.selector.appearance.ok_or("Box appearance")?;
    let target = super::super::questpc7_hoist_story_fixtures::target(owner, at, appearance)?;
    for _ in 0..2 {
        wait_world_action(owner, a).await?;
        let command = a.continuity.next_command_id;
        let reply = super::super::quest_world_callbacks_fixtures::wire(
            owner,
            a,
            command,
            2,
            target.clone(),
        )
        .await?;
        assert_eq!(
            decode_use_result(&reply).map_err(debug)?,
            UseDisposition::Rejected,
            "no reward before Maxxen"
        );
    }
    assert_eq!(appearance, 2469, "the reward object is a Box");
    let personal = row("questpc7-hero-reward")?;
    assert_eq!(reward.item_reward(), personal.item_reward());
    Ok(())
}
