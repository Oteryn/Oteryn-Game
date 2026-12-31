use super::*;
use oteryn_client_runtime::attack::{ActorPosition, EntityDetail, EntityKind, StepDirection};
use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent};

#[test]
fn projection_replaces_visible_actors_and_rejects_stale_selection() {
    let entity = WorldSpatialEntity {
        motion: None,
        display_name: None,
        kind: EntityKind::Creature,
        entity: EntityRef {
            identity: [7; 16],
            generation: 2,
        },
        position: ActorPosition {
            x: 1,
            y: 2,
            floor: 7,
        },
        detail: EntityDetail::Actor {
            direction: StepDirection::South,
            appearance_ref: 1,
            health_percent: 80,
        },
    };
    let mut panel = BattlePanel::default();
    panel.replace_entities(&[entity], Some(7));
    assert_eq!(panel.rows.len(), 1);
    assert_eq!(request(&mut panel, Action::Attack(entity.entity)), None);
    panel.combat = Some(ActorCombatState {
        target: None,
        modes: FightModes::DEFAULT,
        in_fight: false,
    });
    assert_eq!(
        request(&mut panel, Action::Attack(entity.entity)),
        Some(CombatCommand::Attack(entity.entity))
    );
    panel.pending = false;
    panel.replace_entities(
        &[WorldSpatialEntity {
            detail: EntityDetail::Actor {
                direction: StepDirection::South,
                appearance_ref: 1,
                health_percent: 0,
            },
            ..entity
        }],
        Some(7),
    );
    assert!(panel.rows.is_empty(), "the dead leave the list");
    assert_eq!(request(&mut panel, Action::Attack(entity.entity)), None);
    panel.replace_entities(
        &[WorldSpatialEntity {
            kind: EntityKind::Npc,
            ..entity
        }],
        Some(7),
    );
    assert!(panel.rows.is_empty());
    assert_eq!(request(&mut panel, Action::Attack(entity.entity)), None);
    assert_eq!(request(&mut panel, Action::Stop), Some(CombatCommand::Stop));
}

#[test]
fn mode_controls_preserve_other_server_modes() {
    let mut panel = BattlePanel {
        combat: Some(ActorCombatState {
            target: None,
            modes: FightModes::DEFAULT,
            in_fight: false,
        }),
        ..Default::default()
    };
    let modes = FightModes {
        fight_mode: FightMode::Defensive,
        ..FightModes::DEFAULT
    };
    assert_eq!(
        request(&mut panel, Action::Fight(FightMode::Defensive)),
        Some(CombatCommand::Modes(modes))
    );
    assert_eq!(panel.combat.map(|s| s.modes), Some(FightModes::DEFAULT));
    panel.pending = false;
    panel.combat = Some(ActorCombatState {
        target: None,
        modes,
        in_fight: false,
    });
    assert_eq!(
        request(&mut panel, Action::Chase(ChaseMode::Chase)),
        Some(CombatCommand::Modes(FightModes {
            chase: ChaseMode::Chase,
            ..modes
        }))
    );
}

#[test]
fn ctrl_b_toggles_without_claiming_inventory_or_repeats() -> Result<(), Box<dyn std::error::Error>>
{
    let event = |code, modifiers, repeat| NormalizedInputEvent::Key {
        code,
        modifiers,
        repeat,
        state: ButtonState::Pressed,
    };
    assert!(toggle_key(&[event(
        KeyCode::new(5)?,
        Modifiers::one(Modifier::Control),
        false
    )]));
    assert!(!toggle_key(&[event(
        KeyCode::new(5)?,
        Modifiers::one(Modifier::Control),
        true
    )]));
    assert!(!toggle_key(&[event(
        KeyCode::new(12)?,
        Modifiers::one(Modifier::Control),
        false
    )]));
    Ok(())
}

#[test]
fn quick_clicks_are_all_sent_and_shown_at_once() {
    let mut panel = BattlePanel {
        combat: Some(ActorCombatState {
            target: None,
            modes: FightModes::DEFAULT,
            in_fight: false,
        }),
        ..Default::default()
    };
    let offensive = FightModes {
        fight_mode: FightMode::Offensive,
        ..FightModes::DEFAULT
    };
    let both = FightModes {
        chase: ChaseMode::Chase,
        ..offensive
    };
    let shown = |panel: &BattlePanel| panel.shown().map(|state| state.modes);
    assert_eq!(
        request(&mut panel, Action::Fight(FightMode::Offensive)),
        Some(CombatCommand::Modes(offensive))
    );
    assert_eq!(
        request(&mut panel, Action::Chase(ChaseMode::Chase)),
        Some(CombatCommand::Modes(both))
    );
    assert_eq!(shown(&panel), Some(both));
    // The first is taken, the second refused.
    panel.answered(CombatCommand::Modes(offensive), true);
    panel.take_state(Some(ActorCombatState {
        target: None,
        modes: offensive,
        in_fight: false,
    }));
    assert_eq!(shown(&panel), Some(both));
    panel.answered(CombatCommand::Modes(both), false);
    assert_eq!(shown(&panel), Some(offensive));
}

#[test]
fn battle_rows_follow_the_own_actors_floor() {
    let creature = WorldSpatialEntity {
        motion: None,
        display_name: None,
        kind: EntityKind::Creature,
        entity: EntityRef {
            identity: [9; 16],
            generation: 1,
        },
        position: ActorPosition {
            x: 10,
            y: 20,
            floor: 7,
        },
        detail: EntityDetail::Actor {
            direction: StepDirection::South,
            appearance_ref: 1,
            health_percent: 100,
        },
    };
    let upstairs = WorldSpatialEntity {
        display_name: None,
        entity: EntityRef {
            identity: [10; 16],
            generation: 1,
        },
        position: ActorPosition {
            floor: 8,
            ..creature.position
        },
        ..creature
    };
    let mut panel = BattlePanel::default();
    panel.replace_entities(&[creature, upstairs], Some(7));
    assert_eq!(panel.rows, vec![creature]);
    panel.replace_entities(&[creature, upstairs], Some(8));
    assert_eq!(panel.rows, vec![upstairs]);
    panel.replace_entities(&[creature, upstairs], None);
    assert!(panel.rows.is_empty());
}

#[path = "tests/metadata.rs"]
mod metadata;

/// The state can arrive before the answer; an equal attack behind it keeps its own answer.
#[test]
fn an_attack_repeated_after_a_stop_stays_marked_until_its_own_answer() {
    let target = EntityRef {
        identity: [7; 16],
        generation: 2,
    };
    let state = |target| {
        Some(ActorCombatState {
            target,
            modes: FightModes::DEFAULT,
            in_fight: false,
        })
    };
    let marked = |panel: &BattlePanel| panel.shown().and_then(|state| state.target);
    let mut panel = BattlePanel {
        combat: state(None),
        ..Default::default()
    };
    for command in [
        CombatCommand::Attack(target),
        CombatCommand::Stop,
        CombatCommand::Attack(target),
    ] {
        panel.sending(command);
    }
    panel.take_state(state(Some(target)));
    panel.answered(CombatCommand::Attack(target), true);
    assert_eq!(marked(&panel), Some(target));
    assert_eq!(
        panel.sent,
        [CombatCommand::Stop, CombatCommand::Attack(target)]
    );
    panel.answered(CombatCommand::Stop, true);
    panel.take_state(state(None));
    assert_eq!(marked(&panel), Some(target));
    panel.answered(CombatCommand::Attack(target), true);
    panel.take_state(state(Some(target)));
    assert_eq!(marked(&panel), Some(target));
    assert!(panel.sent.is_empty() && panel.applied.is_empty());
}
