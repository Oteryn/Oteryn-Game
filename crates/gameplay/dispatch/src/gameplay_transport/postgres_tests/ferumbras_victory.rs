//! Start at the last form of the admitted fight. No quest tracks are seeded.
use super::{
    AdmittedSession, ComposedFreshAdmission, TestResult,
    fixture::{Harness, debug},
    quest_world_callbacks_fixtures::{callback, scenario::quest_npc_scenario},
    questpc7_ferumbras_fixtures::{admit_room_boss, value},
    questpc7_native_deaths_fixtures::lethal_creature_with_quest_reactions,
};

use oteryn_gameplay_quests::quest::world_callbacks::Position;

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

#[test]
fn habitat_credit_is_distinct_across_paired_tiles() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack("habitats", 256 << 20, || {
        quest_npc_scenario(
            Position {
                x: 33625,
                y: 32665,
                floor: -12,
            },
            Some(150),
            true,
            16,
            |o, a, _| Box::pin(habitats(o, a)),
        )
    })
}

async fn habitats(
    o: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
) -> TestResult {
    use super::questpc7_ferumbras_fixtures::value;
    use crate::foundation::{CommandId, CommandRef};
    use oteryn_gameplay_quests::quest::quest_scripts::{Action, at_creature_step};
    const COUNT: &str = "oteryn:quest-progress/fa/habitat/matches";
    let player = (a.runtime_actor.ok_or("actor")?, a.game_session_id);
    let mut next = 90000;
    let mut distinct = 0;
    for y in [32665, 32683, 32701, 32719] {
        for x in [33626, 33633] {
            distinct += 1;
            for offset in [0, 1] {
                let at = Position {
                    x,
                    y: y + offset,
                    floor: -12,
                };
                let row = at_creature_step(at)
                    .into_iter()
                    .flat_map(|(_, s)| &s.then)
                    .flat_map(|s| &s.actions)
                    .find_map(|act| match act {
                        Action::Credit { callback, .. }
                            if callback.contains("ferumbras-habitat/match") =>
                        {
                            Some(callback)
                        }
                        _ => None,
                    })
                    .ok_or("room credit")?;
                let command = CommandRef::new(player.1, CommandId::new(next).map_err(debug)?);
                next += 1;
                o.owe_credit_for_test(player, command, row);
                o.pay_due_script_debts().await;
                o.refresh_quest_session(a.game_session_id, false).await;
                assert_eq!(value(o, a, COUNT).await?, distinct, "at {at:?}");
            }
        }
    }
    eprintln!("POSTGRES_CASE_COMPLETED habitat_credit_is_distinct_across_paired_tiles");
    Ok(())
}
