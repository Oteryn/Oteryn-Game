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
