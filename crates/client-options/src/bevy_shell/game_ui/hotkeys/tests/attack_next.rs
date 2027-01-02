//! A chord captured in Options replaces the old one in the running game.
use super::*;
use crate::{
    combat_input::{CombatCommand, PlayCommand},
    play::{PlayView, SpecialAction, play_channel},
};
use oteryn_input_actions::{
    ButtonState, KeyCode as NativeKey, Modifier, Modifiers, NormalizedInputEvent,
};
use oteryn_session::{
    ActorPosition, EntityDetail, EntityKind, EntityRef, StepDirection, WorldSpatialEntity,
};
use tokio::sync::mpsc::UnboundedReceiver;

const OLD: &str = "CTRL+SHIFT+F9";
const NEW: &str = "SUPER+F9";
/// USB HID usage of F9.
const F9: u16 = 66;

fn creature(identity: u8, x: i32) -> WorldSpatialEntity {
    WorldSpatialEntity {
        motion: None,
        display_name: None,
        kind: EntityKind::Creature,
        entity: EntityRef {
            identity: [identity; 16],
            generation: 8,
        },
        position: ActorPosition {
            x,
            y: 100,
            floor: 7,
        },
        detail: EntityDetail::Actor {
            direction: StepDirection::South,
            appearance_ref: 1,
            health_percent: 100,
        },
    }
}

/// Presses and releases F9 in the game; returns the creatures it asks to attack.
fn attacks(
    app: &mut App,
    commands: &mut UnboundedReceiver<PlayCommand>,
    modifiers: Modifiers,
) -> Result<Vec<EntityRef>, Box<dyn std::error::Error>> {
    while commands.try_recv().is_ok() {}
    let mut owner = app.world_mut().non_send_mut::<HostOwner>();
    for state in [ButtonState::Pressed, ButtonState::Released] {
        crate::bevy_shell::input::route_keyboard(
            &mut owner,
            NormalizedInputEvent::Key {
                code: NativeKey::new(F9)?,
                state,
                modifiers,
                repeat: false,
            },
            false,
            None,
        );
    }
    Ok(std::iter::from_fn(|| commands.try_recv().ok())
        .filter_map(|command| match command {
            PlayCommand::Battle(CombatCommand::Attack(target)) => Some(target),
            _ => None,
        })
        .collect())
}

#[test]
fn captured_attack_next_chord_replaces_the_old_one_once_options_close() -> TestResult {
    let old = Modifiers::one(Modifier::Control).with(Modifier::Shift);
    let new = Modifiers::one(Modifier::Super);
    let (mut app, _) = editor_app()?;
    let (link, mut commands, outbox) = play_channel();
    link.use_shared_frontend();
    let creatures = vec![creature(1, 101), creature(2, 98)];
    outbox.bevy_hud_fixture(&creatures, None);
    let mut view = PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?
        .with_entities(creatures)?;
    view.use_shared_frontend();
    let rows: Vec<_> = link
        .filtered_battle_rows(0)
        .iter()
        .map(|row| row.entity)
        .collect();
    let [first, second] = rows[..] else {
        return Err(format!("battle list: {rows:?}").into());
    };
    {
        let mut owner = app.world_mut().non_send_mut::<HostOwner>();
        owner.play = Some(crate::bevy_shell::owner::ActivePlay { view, link });
        owner.phase = crate::bevy_shell::owner::Phase::Playing;
        // The binding the player starts with.
        let mut bound = Ok(());
        owner.edit_preferences(|preferences| {
            bound = preferences.assign_custom_hotkey(
                OLD,
                CustomAction::Special {
                    action: SpecialAction::AttackNext,
                },
            );
        });
        bound?;
        owner.apply(true);
        assert!(!owner.modal_active(), "Options closed");
    }
    assert!(attacks(&mut app, &mut commands, new)?.is_empty());
    assert_eq!(attacks(&mut app, &mut commands, old)?, [first]);
    outbox.bevy_hud_attack_reply(first);

    app.world_mut().non_send_mut::<HostOwner>().open_graphics();
    control(&mut app, Control::Select(OLD.into()));
    control(&mut app, Control::Capture);
    app.world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .press(KeyCode::SuperLeft);
    press(&mut app, KeyCode::F9, false);
    assert_eq!(value(&mut app, 0), NEW);
    control(&mut app, Control::Save);
    {
        let mut owner = app.world_mut().non_send_mut::<HostOwner>();
        owner.apply(true);
        assert!(!owner.modal_active(), "Options closed");
    }
    assert!(attacks(&mut app, &mut commands, old)?.is_empty());
    assert_eq!(attacks(&mut app, &mut commands, new)?, [second]);
    Ok(())
}
