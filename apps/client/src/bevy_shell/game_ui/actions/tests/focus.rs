use super::*;

#[test]
fn a_clicked_slot_does_not_keep_focus_so_space_and_enter_cast_nothing_more() -> TestResult {
    use bevy::input::keyboard::{Key, KeyboardInput};
    use bevy::picking::{
        backend::HitData,
        events::{Pointer, PointerClick, PointerPress, PointerRelease},
        pointer::{Location, PointerButton, PointerId},
    };
    let (mut app, mut commands) = fixture()?;
    app.init_resource::<bevy::input_focus::InputFocusVisible>();
    app.add_plugins((
        bevy::ui_widgets::ButtonPlugin,
        bevy::input::InputPlugin,
        bevy::input_focus::InputDispatchPlugin,
        bevy::input_focus::pointer_focus::PointerFocusPlugin,
        bevy::window::WindowPlugin::default(),
    ));
    app.update();
    let button = slot(&mut app, 0)?;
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
    app.world_mut().trigger(PointerPress {
        entity: button,
        pointer: pointer.clone(),
        button: PointerButton::Primary,
        hit: hit.clone(),
        count: 1,
    });
    app.world_mut().flush();
    app.world_mut().trigger(PointerClick {
        entity: button,
        pointer: pointer.clone(),
        button: PointerButton::Primary,
        hit: hit.clone(),
        duration: std::time::Duration::ZERO,
        count: 1,
    });
    app.world_mut().trigger(PointerRelease {
        entity: button,
        pointer,
        button: PointerButton::Primary,
        hit,
    });
    app.update();
    assert!(
        matches!(commands.try_recv()?,crate::combat_input::PlayCommand::Combat(crate::combat_input::CombatCommand::Cast(id)) if id.get() == 71)
    );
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
        assert!(
            commands.try_recv().is_err(),
            "{key_code:?} cast the slot again"
        );
    }
    Ok(())
}
