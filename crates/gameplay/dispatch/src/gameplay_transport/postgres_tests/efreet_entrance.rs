//! Fandom Mal'ouquah and The Djinn War - Efreet Faction/Spoiler, entrance.
use super::{
    AdmittedSession, ComposedFreshAdmission, TestResult,
    classic_quest_native_fixtures::p,
    fixture::debug,
    l6_paradox_native_fixtures::at,
    quest_world_callbacks_fixtures::{scenario::premium_crop_scenario, wire},
};
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use crate::map::overlay::TilePos;
use oteryn_protocol_oteryn::{
    world_object::{UseDisposition, decode_use_result, encode_use_intent},
    world_spatial::{StepDirection, StepDisposition, decode_step_result, encode_step_intent},
};

#[test]
fn efreet_premium_entrance_uses_the_published_doors() -> TestResult {
    let bounds = [p(33046, 32620, 6), p(33053, 32625, 6)];
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "efreet-entrance",
        256 << 20,
        move || {
            premium_crop_scenario(p(33051, 32622, 6), bounds, 29, |owner, a, h| {
                Box::pin(cross(owner, a, h, false))
            })?;
            premium_crop_scenario(p(33051, 32622, 6), bounds, 30, |owner, a, h| {
                Box::pin(cross(owner, a, h, true))
            })
        },
    )
}

async fn cross(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    h: &super::fixture::Harness,
    allowed: bool,
) -> TestResult {
    super::fresh_session_fixtures::publish_open_world_policy(h).await?;
    use crate::gameplay_transport::capabilities::SelectedCapabilities;
    let mut capabilities = a.continuity.selected_capabilities.as_slice().to_vec();
    capabilities.extend([4, 6, 11, 15, 18]);
    capabilities.sort_unstable();
    capabilities.dedup();
    a.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &capabilities)
            .ok_or("world interaction capabilities")?;
    assert!(a.continuity.selected_capabilities.as_slice().contains(&11));
    let outside = p(33051, 32622, 6);
    assert_eq!(at(owner, a).await?, outside);
    for y in [32622, 32623] {
        let door = TilePos {
            x: 33050,
            y,
            floor: -6,
        };
        let target = super::questpc8_authored_programmes_fixtures::object_target(owner, door, 1)?;
        let key = crate::map::view::placement_key(door, 1).ok_or("door key")?;
        let map = owner.bundle_map().ok_or("published map")?;
        assert_eq!(
            map.facts.doors().opening_requirement(key),
            Some(crate::map::door::DoorEntryRequirement::Level(30)),
            "door {door:?}, action {:?}",
            map.facts.action_at(key)
        );
        let payload = encode_use_intent(&target).map_err(debug)?;
        owner.clock_origin -= std::time::Duration::from_secs(2);
        let next = a.continuity.next_command_id;
        let reply = wire(owner, a, next, 2, payload.clone()).await?;
        {
            let runtime = owner.runtime.lock().await;
            let states = owner.states.spell_states.lock().await;
            let player = states
                .get(
                    &runtime,
                    a.runtime_actor.ok_or("player")?,
                    a.game_session_id,
                )
                .ok_or("live character")?;
            assert_eq!(
                player.character_facts().level,
                if allowed { 30 } else { 29 }
            );
        }
        assert_eq!(
            decode_use_result(&reply).map_err(debug)?,
            if allowed {
                UseDisposition::Committed
            } else {
                UseDisposition::Locked
            }
        );
        assert_eq!(wire(owner, a, next, 2, payload).await?, reply);
        if !allowed {
            assert_eq!(at(owner, a).await?, outside);
            continue;
        }
        assert_eq!(at(owner, a).await?, p(33050, y, 6));
        owner.clock_origin -= std::time::Duration::from_secs(2);
        let direction = if y == 32622 {
            StepDirection::West
        } else {
            StepDirection::East
        };
        let reply = wire(
            owner,
            a,
            a.continuity.next_command_id,
            1,
            encode_step_intent(direction),
        )
        .await?;
        assert_eq!(
            decode_step_result(&reply).map_err(debug)?,
            StepDisposition::Moved
        );
        assert_eq!(
            at(owner, a).await?,
            p(if y == 32622 { 33049 } else { 33051 }, y, 6)
        );
    }
    Ok(())
}
