//! The way into a boss room while a step and an attack still wait, over a real session.
use super::*;
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, scenario},
    game_ui::live_client_tests::Live,
};
use bevy::input_focus::InputFocus;
use oteryn_session::activity_scope::{
    self, ActivityScope, ActivityScopeAck, ActivityScopeSnapshot, encode_activity_scope,
    encode_activity_scope_ack,
};

/// Entities, attacks and boss encounters.
const CAPABILITIES: [u32; 3] = [6, attack::CAPABILITY_ATTACK_V1, 117];
const HANDOFF: [u8; 16] = id(30);
const ROOM_SESSION: [u8; 16] = id(31);
const BOSS: EntityRef = EntityRef {
    identity: id(32),
    generation: 1,
};
const IN_ROOM: oteryn_session::ActorPosition = oteryn_session::ActorPosition {
    x: 200,
    y: 200,
    floor: 7,
};

fn battle_row(app: &mut App, target: EntityRef) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &HudAction)>()
        .iter(world)
        .find_map(|(entity, action)| {
            matches!(action.command, Command::Attack(row) if row == target).then_some(entity)
        })
}

fn domain(domain_id: u32, snapshot_type: u32, payload: &[u8]) -> DomainSnapshot<'_> {
    DomainSnapshot {
        domain_id,
        revision: 1,
        snapshot_type,
        payload,
    }
}

fn combat() -> TestResult<Vec<u8>> {
    let state = attack::ActorCombatState {
        target: None,
        modes: attack::FightModes::DEFAULT,
        in_fight: false,
    };
    Ok(attack::encode_actor_combat_state(&state).map_err(oteryn_session::SessionError::Attack)?)
}

/// The barrier of the old session and the whole state of the new one, as the server's shared
/// session owner sends them for a boss room (`connection/serve/activity_transfer.rs` of the dispatch).
fn enter_room(live: &mut Live) -> TestResult {
    let mut scope = ActivityScopeSnapshot {
        handoff: HANDOFF,
        source_session: id(3),
        session: ROOM_SESSION,
        scope: ActivityScope::Instance {
            world: id(4),
            instance: id(33),
        },
        scope_generation: 2,
        connection_generation: 1,
        lease_generation: 2,
        selection: CAPABILITIES.to_vec(),
        requires_ack: true,
    };
    let encode = |scope: &ActivityScopeSnapshot| {
        encode_activity_scope(scope).map_err(|error| format!("{error:?}"))
    };
    let barrier = encode(&scope)?;
    scope.requires_ack = false;
    let projected = encode(&scope)?;
    let placed = |entity: EntityRef, x: i32| WorldSpatialEntity {
        position: oteryn_session::ActorPosition { x, ..IN_ROOM },
        ..player(entity, x)
    };
    let own = EntityRef {
        identity: id(1),
        generation: 1,
    };
    let room =
        spatial::encode_world_spatial_entities_snapshot(&spatial::WorldSpatialEntitiesSnapshot {
            content_generation: CONTENT,
            actor_position: IN_ROOM,
            own_identity: own.identity,
            entities: vec![placed(own, IN_ROOM.x), placed(BOSS, IN_ROOM.x + 1)],
        })
        .map_err(oteryn_session::SessionError::WorldSpatial)?;
    let overlay = wire::world_object::encode_world_object_overlay_snapshot(&[])
        .map_err(oteryn_session::SessionError::WorldObject)?;
    let combat = combat()?;
    // The step was the first command and has no answer yet, so this is the first server frame.
    let barrier = wire::encode_single_chunk_snapshot(
        1,
        1,
        1,
        &[domain(
            activity_scope::STATE_DOMAIN_ACTIVITY_SCOPE,
            1,
            &barrier,
        )],
    )?;
    let state = wire::encode_single_chunk_snapshot(
        1,
        2,
        0,
        &[
            domain(
                wire::world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
                spatial::SNAPSHOT_TYPE_WORLD_SPATIAL_ENTITIES_V2,
                &room,
            ),
            domain(
                wire::world_object::STATE_DOMAIN_WORLD_OBJECT_OVERLAY,
                wire::world_object::SNAPSHOT_TYPE_WORLD_OBJECT_OVERLAY_V1,
                &overlay,
            ),
            domain(
                attack::STATE_DOMAIN_ACTOR_COMBAT_STATE,
                attack::SNAPSHOT_TYPE_ACTOR_COMBAT_STATE_V1,
                &combat,
            ),
            domain(activity_scope::STATE_DOMAIN_ACTIVITY_SCOPE, 1, &projected),
        ],
    )?;
    for frame in barrier.into_iter().chain(state) {
        live.server.write(&frame)?;
    }
    Ok(())
}

#[test]
fn a_boss_room_is_acknowledged_and_gets_no_waiting_command_of_the_old_place() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let combat = combat()?;
            let mut live = Live::new(
                size,
                &CAPABILITIES,
                &[domain(
                    attack::STATE_DOMAIN_ACTOR_COMBAT_STATE,
                    attack::SNAPSHOT_TYPE_ACTOR_COMBAT_STATE_V1,
                    &combat,
                )],
            )?;
            live.client.shown("the row of the player outside", |app| {
                battle_row(app, TARGET)
            })?;

            // The step is sent and gets no answer, so the attack has to wait behind it.
            live.client
                .app
                .world_mut()
                .resource_mut::<InputFocus>()
                .clear();
            live.client.press_chord("ArrowUp")?;
            live.client.app.update();
            live.server.command(
                1,
                wire::world_spatial::COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
                &wire::world_spatial::encode_step_intent(oteryn_session::StepDirection::North),
            )?;
            live.client.click("the row of the player outside", |app| {
                battle_row(app, TARGET)
            })?;

            enter_room(&mut live)?;
            let ack = encode_activity_scope_ack(&ActivityScopeAck {
                handoff: HANDOFF,
                session: ROOM_SESSION,
            })
            .map_err(|error| format!("{error:?}"))?;
            live.server
                .command(1, activity_scope::COMMAND_TYPE_ACTIVITY_SCOPE_ACK, &ack)?;
            // The room's own sequence starts at its complete state, which is number 0.
            live.server.write(&wire::encode_command_result(
                1,
                1,
                1,
                wire::CommandStatus::Accepted,
                &[],
            )?)?;

            live.client
                .wait("only the room's creatures are drawn", |app| {
                    Live::play(app).is_some_and(|play| {
                        let drawn = play.view.visible_entities();
                        drawn.iter().any(|entity| entity.entity == BOSS)
                            && drawn.iter().all(|entity| entity.entity != TARGET)
                    })
                })?;
            live.client
                .shown("the row of the boss", |app| battle_row(app, BOSS))?;
            assert!(battle_row(&mut live.client.app, TARGET).is_none());

            // Neither the step nor the waiting attack comes first: the new attack does.
            live.client
                .click("the row of the boss", |app| battle_row(app, BOSS))?;
            let wanted = attack::encode_attack_target_intent(Some(&BOSS))
                .map_err(oteryn_session::SessionError::Attack)?;
            live.server
                .command(2, attack::COMMAND_TYPE_ATTACK_TARGET_INTENT, &wanted)?;
        }
        Ok(())
    })
}
