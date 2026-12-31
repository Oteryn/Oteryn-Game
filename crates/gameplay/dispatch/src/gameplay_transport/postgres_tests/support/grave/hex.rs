//! The ritual is open. Stand in a cardinal beam, then walk onto the centre.
use super::*;
use oteryn_gameplay_dispatch_core::gameplay_transport::encounter_phases::{Fight, placement};
use oteryn_gameplay_dispatch_quests::gameplay_transport::encounter_phases::apply_wave_curses;
use oteryn_gameplay_entities::MovementFacing;
use oteryn_protocol_oteryn::world_spatial::StepDirection;

pub(super) async fn exercise(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    king: crate::foundation::ExactActorRef,
    now: u64,
) -> TestResult {
    let actor = a.runtime_actor.ok_or("participant")?;
    let initial = owner
        .runtime
        .lock()
        .await
        .read_actor_position(king)
        .map_err(debug)?;
    let (dx, dy, step_in) = match initial.facing().unwrap_or(MovementFacing::South) {
        MovementFacing::North => (0, -1, StepDirection::South),
        MovementFacing::South => (0, 1, StepDirection::North),
        MovementFacing::East => (1, 0, StepDirection::West),
        MovementFacing::West => (-1, 0, StepDirection::East),
    };
    let mut at = initial.position();
    at.x += dx;
    at.y += dy;
    move_ritual_player(owner, a, at).await?;
    let mut runtime = owner.runtime.lock().await;
    let mut states = owner.states.spell_states.lock().await;
    let full = states
        .get(&runtime, actor, a.game_session_id)
        .ok_or("vitals")?
        .vitals()
        .max_health;
    for (offset, roll) in [(0, 99), (2000, 0)] {
        {
            let mut active = states
                .encounter_phases
                .active
                .lock()
                .map_err(|_| "registry")?;
            let phase = active
                .iter_mut()
                .find(|p| matches!(&p.fight, Fight::KingZelos(f) if f.contains_terminal(king)))
                .ok_or("ritual")?;
            let Fight::KingZelos(fight) = &mut phase.fight else {
                return Err("king".into());
            };
            fight.advance_hex(
                &mut runtime,
                now / 1000 + offset,
                || roll,
                |r, p| placement(&phase.cells, r, p),
            );
        }
        apply_wave_curses(&runtime, &mut states, now + offset * 1000);
        let max = states
            .get(&runtime, actor, a.game_session_id)
            .ok_or("vitals")?
            .vitals()
            .max_health;
        assert_eq!(max, if roll == 0 { full * 40 / 100 } else { full });
    }
    let mut away = initial.position();
    away.x -= dx * 2;
    away.y -= dy * 2;
    runtime
        .borrow_movement_position()
        .commit_creature_relocation(king, initial, away)
        .map_err(debug)?;
    drop(states);
    drop(runtime);
    // No free summon cell must leave the condition available for a later step.
    move_ritual_player(owner, a, initial.position()).await?;
    {
        let mut runtime = owner.runtime.lock().await;
        let states = owner.states.spell_states.lock().await;
        let mut active = states
            .encounter_phases
            .active
            .lock()
            .map_err(|_| "registry")?;
        let fight = active
            .iter_mut()
            .find_map(|phase| match &mut phase.fight {
                Fight::KingZelos(f) if f.contains_terminal(king) => Some(f),
                _ => None,
            })
            .ok_or("ritual")?;
        assert!(!fight.cleanse(
            &mut runtime,
            actor,
            a.game_session_id,
            now / 1000 + 2000,
            |_, _| false
        ));
        assert!(
            fight
                .health_limits()
                .any(|(id, session, _)| id == actor && session == a.game_session_id)
        );
    }
    move_ritual_player(owner, a, at).await?;
    for replay in [false, true] {
        if replay {
            move_ritual_player(owner, a, at).await?;
        }
        step(owner, a, step_in).await?;
        let mut runtime = owner.runtime.lock().await;
        let mut states = owner.states.spell_states.lock().await;
        assert_eq!(
            states
                .get(&runtime, actor, a.game_session_id)
                .ok_or("cleansed")?
                .vitals()
                .max_health,
            full
        );
        crate::gameplay_transport::encounter_phases::tick(&mut runtime, &states, now + 2_001_000);
        apply_wave_curses(&runtime, &mut states, now + 2_001_000);
        assert_eq!(
            states
                .get(&runtime, actor, a.game_session_id)
                .ok_or("vitals")?
                .vitals()
                .max_health,
            full
        );
        assert_eq!(
            runtime
                .positioned_melee_census()
                .map_err(debug)?
                .iter()
                .filter(|(id, _, _)| runtime
                    .matches_live_creature_identity(*id, b"oteryn:creature.unleashed_hex"))
                .count(),
            1
        );
    }
    Ok(())
}
