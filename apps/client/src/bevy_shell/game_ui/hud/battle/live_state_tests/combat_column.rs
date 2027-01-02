//! The combat buttons beside the equipment, over a real session that has nothing to tell.
use super::*;
use crate::bevy_shell::{
    click_harness::{SIZES, scenario},
    game_ui::{
        hud::{CombatControl, ExpertControls},
        live_client_tests::batch17_script::{Answer, Played, visible_texts},
    },
};
use oteryn_session::test_support::wire::pvp_expert as expert;

const CAPABILITIES: [u32; 4] = [
    6,
    attack::CAPABILITY_ATTACK_V1,
    expert::CAPABILITY_PVP_EXPERT_V1,
    actor_spell::CAPABILITY_ACTOR_LIVE_STATE_V1,
];

fn buttons(app: &mut App) -> Vec<Entity> {
    let world = app.world_mut();
    world
        .query_filtered::<(Entity, &ComputedNode), With<CombatControl>>()
        .iter(world)
        .filter(|(_, node)| node.size().cmpgt(Vec2::ZERO).all())
        .map(|(entity, _)| entity)
        .collect()
}

/// Every button lies inside the column, the column inside the sidebar, and none on another.
fn inside(played: &mut Played, count: usize) -> TestResult {
    let find = |app: &mut App| {
        let world = app.world_mut();
        world
            .query::<(Entity, &Name)>()
            .iter(world)
            .find_map(|(entity, name)| (name.as_str() == "Combat controls").then_some(entity))
    };
    let (_, column) = played.client.shown("the combat column", find)?;
    let equipment = played
        .client
        .app
        .world()
        .resource::<crate::bevy_shell::game_ui::GameRegions>()
        .equipment;
    let (_, panel) = played
        .client
        .shown("the equipment panel", |_| Some(equipment))?;
    assert!(
        panel.min.x <= column.min.x && column.max.x <= panel.max.x,
        "{column:?} in {panel:?}"
    );
    let controls = buttons(&mut played.client.app);
    assert_eq!(controls.len(), count);
    let mut places: Vec<Rect> = Vec::new();
    for control in controls {
        let (_, place) = played.client.shown("a combat button", |_| Some(control))?;
        assert!(
            place.min.x >= column.min.x - 0.5
                && place.max.x <= column.max.x + 0.5
                && place.min.y >= column.min.y - 0.5
                && place.max.y <= column.max.y + 0.5,
            "{place:?} in the column {column:?}"
        );
        for other in &places {
            assert!(
                place.intersect(*other).size().min_element() <= 0.5,
                "{place:?} over {other:?}"
            );
        }
        places.push(place);
    }
    Ok(())
}

/// OTClient has no line for "nothing": the answers without a target and without a shield leave
/// the sidebar as it was, and the buttons keep their places in it.
#[test]
fn no_target_and_no_shield_leave_the_combat_column_alone() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let initial = expert::ExpertFightModes::default();
            let modes = expert::encode_expert_fight_modes(&initial);
            let combat = attack::encode_actor_combat_state(&attack::ActorCombatState {
                target: None,
                modes: initial.modes,
                in_fight: false,
            })
            .map_err(oteryn_session::SessionError::Attack)?;
            let mut played = Played::new(
                size,
                &CAPABILITIES,
                &[
                    DomainSnapshot {
                        domain_id: attack::STATE_DOMAIN_ACTOR_COMBAT_STATE,
                        revision: 1,
                        snapshot_type: attack::SNAPSHOT_TYPE_ACTOR_COMBAT_STATE_V1,
                        payload: &combat,
                    },
                    DomainSnapshot {
                        domain_id: expert::STATE_DOMAIN_EXPERT_FIGHT_MODES,
                        revision: 1,
                        snapshot_type: 1,
                        payload: &modes,
                    },
                ],
                |kind, _| {
                    Ok(match kind {
                        target_move::COMMAND_TYPE_FOLLOW_STATE => Answer::accept(Vec::new()),
                        actor_spell::COMMAND_TYPE_MANA_SHIELD_REMAINING => {
                            Answer::accept(vec![0; 4])
                        }
                        _ => Answer::reject(Vec::new()),
                    })
                },
            )?;
            played.sent(target_move::COMMAND_TYPE_FOLLOW_STATE)?;
            played.sent(actor_spell::COMMAND_TYPE_MANA_SHIELD_REMAINING)?;
            played.wait("both answers", |app| {
                let state = app
                    .world()
                    .non_send::<HostOwner>()
                    .play
                    .as_ref()
                    .map(|play| play.link.actor_live_state());
                state.is_some_and(|state| {
                    matches!(state.follow, Some(Ok(None)))
                        && matches!(state.shield, Some(Ok(held)) if held.remaining == 0)
                })
            })?;
            // Three attitudes, stand, chase, the expert switch, the secure mode and Stop.
            inside(&mut played, 8)?;
            played.client.click("the expert switch", |app| {
                let world = app.world_mut();
                world
                    .query::<(Entity, &HudAction)>()
                    .iter(world)
                    .find_map(|(entity, action)| {
                        matches!(action.command, Command::ToggleExpert).then_some(entity)
                    })
            })?;
            played.wait("the expert modes", |app| {
                let world = app.world_mut();
                world
                    .query_filtered::<&Node, With<ExpertControls>>()
                    .iter(world)
                    .any(|node| node.display == Display::Grid)
            })?;
            inside(&mut played, 12)?;
            let controls = buttons(&mut played.client.app);
            for control in controls {
                let hint = played
                    .client
                    .app
                    .world()
                    .get::<crate::bevy_shell::hints::Hint>(control);
                assert!(
                    hint.is_some_and(|hint| !hint.0.is_empty()),
                    "every combat button tells what it does"
                );
            }
            let texts = visible_texts(&mut played.client.app);
            assert!(
                !texts.iter().any(|text| EMPTY.contains(&text.as_str())),
                "{texts:?}"
            );
        }
        Ok(())
    })
}
