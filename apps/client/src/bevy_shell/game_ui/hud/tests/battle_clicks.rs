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
