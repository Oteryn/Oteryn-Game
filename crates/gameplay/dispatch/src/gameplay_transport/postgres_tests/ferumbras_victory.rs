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

#[test]
fn rite_follows_four_offerings_and_the_statue() -> TestResult {
    use super::source_map_walk_fixtures::{Place, tile, walk_premium};
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    walk_premium(
        "rite-of-eternal-night",
        Place {
            from: tile(33410, 32370, -13),
            to: tile(33430, 32390, -12),
            start: tile(33423, 32385, -12),
        },
        |p| Box::pin(rite(p)),
    )
}

async fn rite(p: &mut super::source_map_walk_fixtures::Walk<'_, '_, '_, '_>) -> TestResult {
    use super::{explorer_brooch_journey_fixtures::walk_to, source_map_walk_fixtures::tile};
    use oteryn_protocol_oteryn::world_object::UseDisposition::Committed;
    const RITE: &str = "oteryn:item.tibia.i22160";
    const BLOOD: &str = "oteryn:quest-progress/fa/well/blood";
    let at = tile(33423, 32385, -12);
    let well = tile(33422, 32384, -12);
    let statue = tile(33415, 32379, -12);
    for appearance in [20374, 20379, 15487, 22166, 22167, 22168, 22169] {
        assert!(
            p.owner
                .bundle_map()
                .ok_or("map")?
                .facts
                .movement_item_facts(appearance)
                .is_some(),
            "missing well appearance {appearance}"
        );
    }
    p.give(RITE, at).await?;
    assert_ne!(p.use_tool(RITE, well, 2).await?, Committed);
    for id in [3661, 22170, 22158, 9685] {
        let item = format!("oteryn:item.tibia.i{id}");
        p.give(&item, at).await?;
        assert_eq!(
            p.use_tool(&item, well, 2).await?,
            Committed,
            "offering {id}"
        );
    }
    assert_eq!(
        p.track("oteryn:quest-progress/fa/well/count").await?,
        Some(4)
    );
    assert_ne!(p.use_tool(RITE, well, 2).await?, Committed);
    let route = [
        tile(33420, 32385, -12),
        tile(33420, 32381, -12),
        tile(33416, 32381, -12),
    ];
    for step in route {
        walk_to(p.owner, p.admitted, step).await?;
    }
    walk_to(p.owner, p.admitted, tile(33416, 32380, -12)).await?;
    assert_eq!(p.use_object(statue, 2).await?, Committed);
    assert_ne!(p.track(BLOOD).await?, Some(1));
    for step in route.into_iter().rev() {
        walk_to(p.owner, p.admitted, step).await?;
    }
    walk_to(p.owner, p.admitted, at).await?;
    assert_eq!(p.use_tool(RITE, well, 2).await?, Committed);
    assert_eq!(p.track(BLOOD).await?, Some(1));
    assert!(
        p.owner
            .bundle_map()
            .ok_or("map")?
            .facts
            .timed_swap_open("fa/well")
    );
    p.owner
        .refresh_quest_session(p.admitted.game_session_id, false)
        .await;
    assert_ne!(p.use_tool(RITE, well, 2).await?, Committed);
    assert_eq!(p.track(BLOOD).await?, Some(1));
    eprintln!("POSTGRES_CASE_COMPLETED rite_follows_four_offerings_and_the_statue");
    Ok(())
}

#[test]
fn tevon_requires_the_soul_and_both_topics() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack("tevon", 256 << 20, || {
        quest_npc_scenario(
            Position {
                x: 33451,
                y: 32805,
                floor: -11,
            },
            Some(150),
            true,
            16,
            |o, a, h| Box::pin(tevon(o, a, h)),
        )
    })
}

async fn tevon(
    o: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    use super::classic_quests_fixtures::{install_positions, talk_expecting};
    use crate::foundation::{CommandId, CommandRef};
    use crate::gameplay_transport::connection::{FreshAdmissionAuthority, UseCommand};
    use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition::{Ok as Accepted, Rejected};
    use oteryn_protocol_oteryn::npc_service::NpcTalkIntent;
    const DOOR: &str = "oteryn:quest-progress/quest/u10_90/ferumbras_ascension/tarbaz_door";
    super::qengine_outfit_stories_fixtures::seed_quest_prerequisites(
        h,
        o,
        a,
        &[("oteryn:quest-progress/fa/notes".to_owned(), 2)],
        168,
    )
    .await?;
    o.refresh_quest_session(a.game_session_id, false).await;
    let player = (a.runtime_actor.ok_or("actor")?, a.game_session_id);
    let command = CommandRef::new(player.1, CommandId::new(8000).map_err(debug)?);
    let lure = callback("authored-ferumbras-tarbaz-soul")?;
    o.owe_credit_for_test(player, command, &lure.key);
    o.pay_due_script_debts().await;
    o.refresh_quest_session(a.game_session_id, false).await;
    assert_eq!(
        value(o, a, DOOR).await?,
        -1,
        "lure alone cannot open the door"
    );
    assert_eq!(value(o, a, "oteryn:quest-progress/fa/soul").await?, 1);
    let [npc] = install_positions(
        o,
        a,
        ["oteryn:npc.ellipses"],
        [Position {
            x: 33449,
            y: 32805,
            floor: -11,
        }],
    )
    .await?;
    talk_expecting(o, a, npc, 8001, "hi", Accepted).await?;
    assert_eq!(
        o.npc_talk(
            player.0,
            UseCommand {
                game_session_id: player.1,
                command_id: 8002,
                item_fence: Some(
                    o.current_quest_fence(player.1)
                        .await
                        .map_err(|()| "fence")?
                        .ok_or("fence")?
                        .item_fence()
                )
            },
            NpcTalkIntent {
                npc_actor: npc,
                text: "tevon".into()
            }
        )
        .await
        .disposition,
        Rejected
    );
    assert_eq!(value(o, a, DOOR).await?, -1);
    talk_expecting(o, a, npc, 8003, "mission", Accepted).await?;
    assert_eq!(value(o, a, DOOR).await?, -1);
    talk_expecting(o, a, npc, 8004, "tevon", Accepted).await?;
    o.refresh_quest_session(a.game_session_id, false).await;
    assert_eq!(value(o, a, DOOR).await?, 1);
    assert_eq!(
        o.npc_talk(
            player.0,
            UseCommand {
                game_session_id: player.1,
                command_id: 8005,
                item_fence: Some(
                    o.current_quest_fence(player.1)
                        .await
                        .map_err(|()| "fence")?
                        .ok_or("fence")?
                        .item_fence()
                )
            },
            NpcTalkIntent {
                npc_actor: npc,
                text: "tevon".into()
            }
        )
        .await
        .disposition,
        Rejected
    );
    assert_eq!(value(o, a, DOOR).await?, 1);
    eprintln!("POSTGRES_CASE_COMPLETED tevon_requires_the_soul_and_both_topics");
    Ok(())
}
