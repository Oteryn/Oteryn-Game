//! A monster is attacked while another owner has the spell lane. Only another player waits for
//! it, because the legality of that attack is read from the database.
use super::TestResult;
use super::fixture::{Harness, debug};
use super::two_player_world_fixtures::{ATTACK_FIELD, run_two_players};
use crate::durability::observe_passes;
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::connection::AdmittedSession;
use oteryn_protocol_oteryn::attack::AttackIntentDisposition;
use oteryn_protocol_oteryn::refusal_detail::RefusalDetail;
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
use std::time::Duration;

const RAT: &str = "oteryn:creature.rat";

#[test]
fn a_monster_is_attacked_beside_a_held_lane_postgres() -> TestResult {
    run_two_players(ATTACK_FIELD, exercise)
}

async fn exercise(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    _harness: &Harness,
    [player, other]: [AdmittedSession; 2],
) -> TestResult {
    let actor = player.runtime_actor.ok_or("actor")?;
    let session = player.game_session_id;
    let rival = other.runtime_actor.ok_or("the other player")?;
    let native = owner
        .active_generation
        .and_then(|active| active.native_gameplay())
        .ok_or("native gameplay")?;
    let (rat, rival) = {
        let mut runtime = owner.runtime.lock().await;
        runtime
            .install_companion_policies(native.policies().clone())
            .map_err(debug)?;
        let health = runtime.companion_policy(RAT).map_err(debug)?.maximum_health;
        runtime
            .realize_activation_spawns(vec![(
                vec![(7, 0, 7)],
                60_000,
                5_000,
                RAT.into(),
                u64::try_from(health)?,
            )])
            .map_err(debug)?;
        let visible = runtime.visible_entities();
        let rat = visible.creatures.first().ok_or("the rat")?;
        let rival = visible
            .players
            .iter()
            .find(|row| row.actor == rival)
            .ok_or("the row of the other player")?;
        (
            EntityRef {
                identity: rat.actor.placement_identity(),
                generation: rat.generation,
            },
            EntityRef {
                identity: rival.actor.placement_identity(),
                generation: rival.generation,
            },
        )
    };

    {
        // Each fact the choice of a monster needs, so a missing one names itself.
        let runtime = owner.runtime.lock().await;
        let now = owner.owner_now().get();
        runtime
            .current_player_reentry_protection(actor, session, now)
            .map_err(|error| format!("reentry: {error:?}"))?;
        let room = owner.rooms.gate_attack_target().ok_or("combat room")?;
        for creature in runtime.visible_entities().creatures {
            let at = runtime
                .read_actor_position(creature.actor)
                .map_err(debug)?
                .position();
            oteryn_gameplay_dispatch_core::gameplay_transport::attack::in_protection_zone(room, at)
                .ok_or_else(|| format!("no tile facts at {at:?}"))?;
            runtime
                .companion_snapshot(creature.actor)
                .map_err(|error| format!("creature: {error:?}"))?;
        }
    }
    let held = owner.optional_spell_lane_permit().await.ok_or("the lane")?;
    let attack = async |command_id, target| {
        observe_passes(tokio::time::timeout(
            Duration::from_secs(1),
            owner.select_attack_target_with_refusal(actor, session, command_id, Some(target)),
        ))
        .await
    };
    let (answer, passes) = attack(1, rat).await;
    assert_eq!(answer?, Ok(AttackIntentDisposition::Ok));
    assert_eq!(passes, 0, "nothing stored decides a monster");
    let (answer, _) = attack(2, rival).await;
    assert!(
        matches!(answer, Err(_) | Ok(Err(RefusalDetail::Busy))),
        "another player waits for the lane: {answer:?}"
    );
    drop(held);
    Ok(())
}
