use super::*;

#[test]
fn an_attack_click_survives_a_battle_list_change() -> TestResult {
    let (mut app, mut commands, outbox) = app()?;
    let target = row(7);
    let mut newcomer = row(3);
    newcomer.entity.identity = [1; 16];
    let pressed = attack_control(&mut app, target.entity).ok_or("battle row")?;
    for rows in [vec![newcomer, target], vec![target, newcomer], vec![target]] {
        outbox.bevy_hud_fixture(&rows, None);
        app.update();
        assert_eq!(
            attack_control(&mut app, target.entity),
            Some(pressed),
            "the row under the pointer was rebuilt"
        );
        let mut shown = app.world_mut().query::<&HudAction>();
        assert_eq!(
            shown
                .iter(app.world())
                .filter(|action| matches!(action.command, Command::Attack(_)))
                .count(),
            rows.len()
        );
    }
    primary_battle_click(&mut app, pressed);
    assert!(
        matches!(commands.try_recv(), Ok(PlayCommand::Battle(CombatCommand::Attack(id))) if id == target.entity)
    );
    Ok(())
}

#[test]
fn a_clicked_battle_row_does_not_keep_focus_so_space_and_enter_send_nothing() -> TestResult {
    use bevy::input::keyboard::{Key, KeyboardInput};
    use bevy::picking::{
        backend::HitData,
        events::{Pointer, PointerDragEnd, PointerPress, PointerRelease},
        pointer::{Location, PointerButton, PointerId},
    };
    let (mut app, mut commands, outbox) = app()?;
    app.init_resource::<bevy::input_focus::InputFocusVisible>()
        .init_resource::<bevy::input_focus::InputFocus>();
    app.add_plugins((
        bevy::input::InputPlugin,
        bevy::input_focus::InputDispatchPlugin,
        bevy::input_focus::pointer_focus::PointerFocusPlugin,
        bevy::window::WindowPlugin::default(),
    ));
    app.update();
    let button = attack_control(&mut app, row(7).entity).ok_or("battle row")?;
    let pointer = Pointer::new(
        PointerId::Mouse,
        Location {
            target: bevy::camera::NormalizedRenderTarget::None {
                width: 100,
                height: 100,
            },
            position: Vec2::ZERO,
        },
    );
    let hit = HitData::new(Entity::PLACEHOLDER, 0., None, None);
    let press = PointerPress {
        entity: button,
        pointer: pointer.clone(),
        button: PointerButton::Primary,
        hit: hit.clone(),
        count: 1,
    };
    app.world_mut().trigger(press.clone());
    app.world_mut().flush();
    primary_battle_click(&mut app, button);
    app.world_mut().trigger(PointerRelease {
        entity: button,
        pointer: pointer.clone(),
        button: PointerButton::Primary,
        hit,
    });
    app.world_mut().flush();
    assert!(matches!(
        commands.try_recv()?,
        PlayCommand::Battle(CombatCommand::Attack(_))
    ));
    outbox.bevy_hud_target(row(7).entity);
    app.update();
    let window = app
        .world_mut()
        .query_filtered::<Entity, With<bevy::window::PrimaryWindow>>()
        .single(app.world())?;
    for (key_code, logical_key) in [(KeyCode::Space, Key::Space), (KeyCode::Enter, Key::Enter)] {
        app.world_mut().write_message(KeyboardInput {
            key_code,
            logical_key,
            state: bevy::input::ButtonState::Pressed,
            text: None,
            repeat: false,
            window,
        });
        app.update();
        assert!(commands.try_recv().is_err(), "{key_code:?} reached the row");
    }
    app.world_mut().trigger(press);
    app.world_mut().flush();
    app.world_mut().trigger(PointerDragEnd {
        entity: button,
        pointer,
        button: PointerButton::Primary,
        distance: Vec2::new(0., 40.),
    });
    app.world_mut().flush();
    assert_eq!(
        app.world()
            .resource::<bevy::input_focus::InputFocus>()
            .get(),
        None
    );
    Ok(())
}

/// Whether the row of `target` draws the red frame of the attacked creature.
fn framed(app: &mut App, target: EntityRef) -> Result<bool, Box<dyn std::error::Error>> {
    let row = attack_control(app, target).ok_or("battle row")?;
    app.world_mut()
        .query_filtered::<(&ChildOf, &BorderColor), With<battle::TargetFrame>>()
        .iter(app.world())
        .find_map(|(parent, border)| {
            (parent.parent() == row)
                .then(|| *border == BorderColor::all(Color::srgb_u8(220, 40, 40)))
        })
        .ok_or_else(|| "target frame".into())
}

#[test]
fn clicking_a_battle_row_attacks_it_and_clicking_it_again_disengages() -> TestResult {
    let (mut app, mut commands, outbox) = app()?;
    let target = row(7);
    let mut other = row(3);
    other.entity.identity = [1; 16];
    outbox.bevy_hud_fixture(&[other, target], None);
    app.update();
    assert!(!framed(&mut app, target.entity)?);

    let button = attack_control(&mut app, target.entity).ok_or("battle row")?;
    primary_battle_click(&mut app, button);
    assert!(matches!(
        commands.try_recv()?,
        PlayCommand::Battle(CombatCommand::Attack(id)) if id == target.entity
    ));
    outbox.bevy_hud_attack_reply(target.entity);
    app.update();
    assert!(framed(&mut app, target.entity)?);
    assert!(!framed(&mut app, other.entity)?);

    let button = attack_control(&mut app, target.entity).ok_or("battle row")?;
    primary_battle_click(&mut app, button);
    assert!(matches!(
        commands.try_recv()?,
        PlayCommand::Battle(CombatCommand::Stop)
    ));
    outbox.bevy_hud_fixture(&[other, target], None);
    app.update();
    assert!(!framed(&mut app, target.entity)?);
    assert!(commands.try_recv().is_err());
    Ok(())
}

#[test]
fn the_toggle_chase_key_switches_the_checked_chase_button() -> TestResult {
    use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent};
    fn checked(app: &mut App) -> Vec<ChaseMode> {
        app.world_mut()
            .query_filtered::<&HudAction, With<bevy::ui::Checked>>()
            .iter(app.world())
            .filter_map(|action| match action.command {
                Command::Chase(mode) => Some(mode),
                _ => None,
            })
            .collect()
    }
    let (mut app, mut commands, outbox) = app()?;
    {
        let mut owner = app.world_mut().non_send_mut::<HostOwner>();
        let play = owner.play.as_mut().ok_or("play")?;
        play.view.use_shared_frontend();
        play.link.use_shared_frontend();
        let mut preferences = owner.settings.preferences.clone();
        preferences.assign_custom_hotkey(
            "CTRL+SHIFT+F9",
            crate::play::CustomAction::Special {
                action: crate::play::SpecialAction::ToggleChase,
            },
        )?;
        owner.settings.apply(preferences);
    }
    app.update();
    let before = checked(&mut app);
    assert_eq!(before.len(), 1);

    app.world_mut().non_send_mut::<HostOwner>().route_input(
        &[NormalizedInputEvent::Key {
            code: KeyCode::new(66)?,
            state: ButtonState::Pressed,
            modifiers: Modifiers::one(Modifier::Control).with(Modifier::Shift),
            repeat: false,
        }],
        false,
    );
    let modes = std::iter::from_fn(|| commands.try_recv().ok())
        .find_map(|command| match command {
            PlayCommand::Battle(CombatCommand::Modes(modes)) => Some(modes),
            _ => None,
        })
        .ok_or("chase command")?;
    assert_ne!(modes.chase, before[0]);
    outbox.battle_publish(
        Some(oteryn_session::ActorCombatState {
            target: None,
            modes,
            in_fight: false,
        }),
        Some(7),
        &[row(7)],
    );
    app.update();
    assert_eq!(checked(&mut app), [modes.chase]);
    Ok(())
}
