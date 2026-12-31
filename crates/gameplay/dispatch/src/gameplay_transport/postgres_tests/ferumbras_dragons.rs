//! Crystal 201189f8 creaturescripts_death_dragon.lua. Run the real death subscribers
//! twice per lethal command, then advance the admitted fight's clock.
use super::{
    AdmittedSession, ComposedFreshAdmission, TestResult,
    fixture::debug,
    quest_world_callbacks_fixtures::{callback, scenario::quest_npc_scenario, world_with_cells},
    questpc7_ferumbras_fixtures::{admit_room_boss, guardian},
    questpc7_native_deaths_fixtures::{
        lethal_creature_with_quest_reactions, prepare_native_hunter,
    },
};
use crate::gameplay_transport::encounter_phases::tick;

#[test]
fn death_dragon_revives_once_only_during_its_fight() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack("ragiaz", 256 << 20, || {
        let room = callback("boss-fight-ragiaz")?
            .effects
            .encounter
            .clone()
            .ok_or("room")?;
        quest_npc_scenario(
            room.players[0].to,
            callback("authored-ferumbras-entrance")?.minimum_level,
            true,
            16,
            |o, a, _| Box::pin(fight(o, a)),
        )
    })
}

async fn fight(o: &mut ComposedFreshAdmission<'_, '_, '_>, a: &mut AdmittedSession) -> TestResult {
    prepare_native_hunter(o, a).await?;
    let row = callback("boss-fight-ragiaz")?;
    let room = row.effects.encounter.as_ref().ok_or("encounter")?;
    let dragon = room
        .monsters
        .iter()
        .position(|m| m.creature == "oteryn:creature.death_dragon")
        .ok_or("dragon")?;
    let at = room.monsters[dragon].position;
    let who = &room.monsters[dragon].creature;
    let mut cells: Vec<_> = room.monsters.iter().map(|m| m.position).collect();
    cells.push(room.players[0].to);
    let world = world_with_cells(&row, row.selector.position.ok_or("lever")?, &cells)?;
    o.movement_cells =
        std::sync::Arc::new(world.movement_cells(o.movement_cells()).map_err(debug)?).into();
    let stray = admit_room_boss(o, who, at).await?;
    lethal_creature_with_quest_reactions(o, a, stray, 7100, who).await?;
    let mut actors = vec![];
    for m in &room.monsters {
        actors.push(admit_room_boss(o, &m.creature, m.position).await?);
    }
    let now = o.owner_now().get();
    let phase = oteryn_gameplay_dispatch_quests::gameplay_transport::encounter_phases::bind(
        &mut *o.runtime.lock().await,
        room,
        &row.key,
        1,
        &actors,
        &[(a.runtime_actor.ok_or("actor")?, a.game_session_id)],
        vec![],
        None,
        o.movement_cells().clone(),
        now,
    )
    .map_err(debug)?;
    o.states
        .spell_states
        .lock()
        .await
        .encounter_phases
        .active
        .lock()
        .map_err(|_| "registry")?
        .push(phase);
    lethal_creature_with_quest_reactions(o, a, actors[dragon], 7101, who).await?;
    let start = o.owner_now().get();
    for elapsed in [0, 999_999, 1_000_000, 2_000_000] {
        let mut runtime = o.runtime.lock().await;
        let states = o.states.spell_states.lock().await;
        let _ = tick(&mut runtime, &states, start + elapsed);
        drop(states);
        drop(runtime);
        let current = guardian(o, at).await?;
        if elapsed < 1_000_000 {
            assert!(current.is_none(), "early revival");
        } else {
            assert_ne!(current.ok_or("no revival")?, actors[dragon]);
        }
    }
    eprintln!("POSTGRES_CASE_COMPLETED death_dragon_revives_once_only_during_its_fight");
    Ok(())
}

#[test]
fn mazoran_damage_only_on_a_new_step_during_active_lava() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "active-lava",
        256 << 20,
        || {
            let row = callback("boss-fight-mazoran")?;
            let room = row.effects.encounter.as_ref().ok_or("room")?;
            quest_npc_scenario(room.players[0].to, Some(150), true, 16, |o, a, _| {
                Box::pin(lava(o, a))
            })
        },
    )
}

async fn lava(o: &mut ComposedFreshAdmission<'_, '_, '_>, a: &mut AdmittedSession) -> TestResult {
    use super::quest_world_callbacks_fixtures::world_with_objects;
    use super::questpc7_ferumbras_fixtures::step;
    use oteryn_gameplay_dispatch_core::gameplay_transport::encounter_phases::Fight;
    use oteryn_protocol_oteryn::world_spatial::StepDirection;
    prepare_native_hunter(o, a).await?;
    let row = callback("boss-fight-mazoran")?;
    let room = row.effects.encounter.as_ref().ok_or("room")?;
    let boss = &room.monsters[0];
    let at = room.players[0].to;
    let west = oteryn_gameplay_quests::quest::world_callbacks::Position { x: at.x - 1, ..at };
    let world = world_with_objects(
        &row,
        row.selector.position.ok_or("lever")?,
        &[(at, 7062), (west, 21494), (boss.position, 7063)],
        &[21494],
    )?;
    o.movement_cells =
        std::sync::Arc::new(world.movement_cells(o.movement_cells()).map_err(debug)?).into();
    let target = admit_room_boss(o, &boss.creature, boss.position).await?;
    let now = o.owner_now().get();
    let player = a.runtime_actor.ok_or("player")?;
    let session = a.game_session_id;
    let mut phase = oteryn_gameplay_dispatch_quests::gameplay_transport::encounter_phases::bind(
        &mut *o.runtime.lock().await,
        room,
        &row.key,
        1,
        &[target],
        &[(player, session)],
        vec![],
        None,
        o.movement_cells().clone(),
        now,
    )
    .map_err(debug)?;
    let Fight::BossRoom(fight) = &mut phase.fight else {
        return Err("fight".into());
    };
    fight.hear_cast(
        &*o.runtime.lock().await,
        target,
        ("oteryn:ability.spell.mazoran_fire", "cast"),
    );
    {
        let mut runtime = o.runtime.lock().await;
        let states = o.states.spell_states.lock().await;
        states
            .encounter_phases
            .active
            .lock()
            .map_err(|_| "registry")?
            .push(phase);
        let _ = tick(&mut runtime, &states, now);
        let _ = tick(&mut runtime, &states, now + 3_000_000);
    }
    o.clock_origin = o
        .clock_origin
        .checked_sub(std::time::Duration::from_secs(3))
        .ok_or("clock")?;
    step(o, a, StepDirection::East).await?;
    let mut runtime = o.runtime.lock().await;
    let states = o.states.spell_states.lock().await;
    let registry = &states.encounter_phases;
    registry.step_timed(&mut runtime, player, session, now / 1000 + 3001);
    {
        let mut active = registry.active.lock().map_err(|_| "registry")?;
        let Fight::BossRoom(fight) = &mut active[0].fight else {
            return Err("fight".into());
        };
        assert_eq!(
            fight.hits.len(),
            1,
            "one real step, even with a repeated callback"
        );
        assert_eq!(fight.hits[0].amount, 1500);
    }
    drop(states);
    drop(runtime);
    step(o, a, StepDirection::West).await?;
    let mut runtime = o.runtime.lock().await;
    let states = o.states.spell_states.lock().await;
    let mut active = states
        .encounter_phases
        .active
        .lock()
        .map_err(|_| "registry")?;
    let Fight::BossRoom(fight) = &mut active[0].fight else {
        return Err("fight".into());
    };
    assert_eq!(fight.hits.len(), 1, "permanent lava stays inert");
    drop(active);
    let _ = tick(&mut runtime, &states, now + 8_000_000);
    Ok(())
}

#[test]
fn zamulosh_replaces_weak_doubles_and_checks_the_team() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack("doubles", 256 << 20, || {
        let row = callback("boss-fight-zamulosh")?;
        let room = row.effects.encounter.as_ref().ok_or("room")?;
        quest_npc_scenario(room.players[0].to, Some(150), true, 16, |o, a, _| {
            Box::pin(doubles(o, a))
        })
    })
}

async fn doubles(
    o: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
) -> TestResult {
    use super::quest_world_callbacks_fixtures::local;
    use oteryn_gameplay_dispatch_core::gameplay_transport::encounter_phases::Fight;
    const WEAK: &str = "oteryn:creature.zamulosh3";
    prepare_native_hunter(o, a).await?;
    let row = callback("boss-fight-zamulosh")?;
    let room = row.effects.encounter.as_ref().ok_or("room")?;
    let boss = &room.monsters[0];
    let mut cells = vec![];
    for x in 33638..=33648 {
        for y in 32752..=32761 {
            cells.push(oteryn_gameplay_quests::quest::world_callbacks::Position {
                x,
                y,
                floor: -11,
            });
        }
    }
    let world = world_with_cells(&row, row.selector.position.ok_or("lever")?, &cells)?;
    o.movement_cells =
        std::sync::Arc::new(world.movement_cells(o.movement_cells()).map_err(debug)?).into();
    let target = admit_room_boss(o, &boss.creature, boss.position).await?;
    let now = o.owner_now().get();
    let player = a.runtime_actor.ok_or("player")?;
    let phase = oteryn_gameplay_dispatch_quests::gameplay_transport::encounter_phases::bind(
        &mut *o.runtime.lock().await,
        room,
        &row.key,
        1,
        &[target],
        &[(player, a.game_session_id)],
        vec![],
        None,
        o.movement_cells().clone(),
        now,
    )
    .map_err(debug)?;
    let victim = {
        let mut runtime = o.runtime.lock().await;
        let states = o.states.spell_states.lock().await;
        states
            .encounter_phases
            .active
            .lock()
            .map_err(|_| "registry")?
            .push(phase);
        let _ = tick(&mut runtime, &states, now);
        let active = states
            .encounter_phases
            .active
            .lock()
            .map_err(|_| "registry")?;
        let Fight::BossRoom(fight) = &active[0].fight else {
            return Err("room".into());
        };
        let weak: Vec<_> = fight
            .members
            .iter()
            .filter(|m| m.creature == WEAK)
            .collect();
        assert_eq!(weak.len(), 5);
        weak[0].actor
    };
    lethal_creature_with_quest_reactions(o, a, victim, 7102, WEAK).await?;
    let mut runtime = o.runtime.lock().await;
    let states = o.states.spell_states.lock().await;
    let _ = tick(&mut runtime, &states, now + 1_000_000);
    {
        let mut active = states
            .encounter_phases
            .active
            .lock()
            .map_err(|_| "registry")?;
        let Fight::BossRoom(fight) = &mut active[0].fight else {
            return Err("room".into());
        };
        assert_eq!(
            fight
                .members
                .iter()
                .filter(|m| m.creature == WEAK && m.actor != victim)
                .count(),
            5
        );
        assert_ne!(
            runtime
                .read_actor_position(player)
                .map_err(debug)?
                .position(),
            local(oteryn_gameplay_quests::quest::world_callbacks::Position {
                x: 33644,
                y: 32757,
                floor: -11
            })
        );
        for _ in 0..2 {
            fight.hear_cast(
                &runtime,
                target,
                ("oteryn:ability.spell.zamulosh_tp", "first"),
            );
        }
    }
    let _ = tick(&mut runtime, &states, now + 2_000_000);
    assert_eq!(
        runtime
            .read_actor_position(player)
            .map_err(debug)?
            .position(),
        local(oteryn_gameplay_quests::quest::world_callbacks::Position {
            x: 33644,
            y: 32757,
            floor: -11
        })
    );
    Ok(())
}
