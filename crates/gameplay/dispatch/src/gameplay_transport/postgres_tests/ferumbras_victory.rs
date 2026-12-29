//! Start at the last form of the admitted fight. No quest tracks are seeded.
use super::{
    AdmittedSession, ComposedFreshAdmission, TestResult,
    fixture::{Harness, debug},
    quest_world_callbacks_fixtures::{callback, scenario::quest_npc_scenario},
    questpc7_ferumbras_fixtures::{admit_room_boss, value},
    questpc7_native_deaths_fixtures::lethal_creature_with_quest_reactions,
};

const SHELL: &str = "oteryn:creature.ferumbras_mortal_shell";

#[test]
fn ferumbras_victory_requires_the_admitted_shell() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "ferumbras-victory",
        256 << 20,
        || {
            let room = callback("boss-fight-ferumbras")?
                .effects
                .encounter
                .clone()
                .ok_or("room")?;
            quest_npc_scenario(
                room.players[0].to,
                callback("authored-ferumbras-entrance")?.minimum_level,
                true,
                16,
                |o, a, h| Box::pin(victory(o, a, h)),
            )
        },
    )
}

async fn victory(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    _h: &Harness,
) -> TestResult {
    super::questpc7_native_deaths_fixtures::prepare_native_hunter(owner, a).await?;
    let fight = callback("boss-fight-ferumbras")?;
    let chest = callback("questpc7-ferumbras-reward")?;
    let mut room = fight.effects.encounter.clone().ok_or("encounter")?;
    room.monsters
        .retain(|m| m.creature == "oteryn:creature.ascending_ferumbras");
    let [boss] = room.monsters.as_mut_slice() else {
        return Err("boss".into());
    };
    boss.creature = SHELL.into();
    let at = boss.position;
    let stray = admit_room_boss(owner, SHELL, room.monsters[0].position).await?;
    lethal_creature_with_quest_reactions(owner, a, stray, 7001, SHELL).await?;
    assert_eq!(value(owner, a, &chest.storage[0].track).await?, -1);
    let target = admit_room_boss(owner, SHELL, at).await?;
    let phase = oteryn_gameplay_dispatch_quests::gameplay_transport::encounter_phases::bind(
        &mut *owner.runtime.lock().await,
        &room,
        &fight.key,
        1,
        &[target],
        &[(a.runtime_actor.ok_or("actor")?, a.game_session_id)],
        vec![],
        None,
        owner.movement_cells().clone(),
        owner.owner_now().get(),
    )
    .map_err(debug)?;
    owner
        .states
        .spell_states
        .lock()
        .await
        .encounter_phases
        .active
        .lock()
        .map_err(|_| "registry")?
        .push(phase);
    // The fixture publishes the lethal command twice.
    lethal_creature_with_quest_reactions(owner, a, target, 7002, SHELL).await?;
    for guard in &chest.storage {
        assert_eq!(
            value(owner, a, &guard.track).await?,
            guard.minimum,
            "{}",
            guard.track
        );
    }
    eprintln!("POSTGRES_CASE_COMPLETED ferumbras_victory");
    Ok(())
}
