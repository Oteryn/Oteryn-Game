use super::*;

#[test]
fn npc_shop_focused_arrows_accumulate_before_projection() -> Result {
    use bevy::{
        input::{
            ButtonState,
            keyboard::{Key, KeyboardInput},
        },
        input_focus::dispatch_focused_input,
        window::PrimaryWindow,
    };

    for (keys, quantity) in [
        ([KeyCode::ArrowRight; 2], 19),
        ([KeyCode::ArrowLeft; 2], 15),
        ([KeyCode::ArrowRight, KeyCode::ArrowLeft], 17),
        ([KeyCode::ArrowLeft, KeyCode::ArrowRight], 17),
    ] {
        let (host, mut commands, _) = fixture()?;
        let mut app = open_trade(host)?;
        let slider = slider_at(&mut app, 17.)?;
        app.add_message::<KeyboardInput>()
            .add_systems(PreUpdate, dispatch_focused_input::<KeyboardInput>);
        let window = app.world_mut().spawn(PrimaryWindow).id();
        app.world_mut()
            .resource_mut::<InputFocus>()
            .set(slider, bevy::input_focus::FocusCause::Navigated);
        for key_code in keys {
            app.world_mut().write_message(KeyboardInput {
                key_code,
                logical_key: if key_code == KeyCode::ArrowRight {
                    Key::ArrowRight
                } else {
                    Key::ArrowLeft
                },
                state: ButtonState::Pressed,
                text: None,
                repeat: false,
                window,
            });
        }
        app.world_mut().run_schedule(PreUpdate);
        submit_trade(&mut app, &mut commands, quantity)?;
    }
    Ok(())
}

#[test]
fn npc_shop_pending_trade_preserves_disabled_slider_quantity() -> Result {
    use bevy::{
        ui::InteractionDisabled,
        ui_widgets::{SliderRange, SliderThumb, SliderValue},
    };

    let (host, mut commands, _) = fixture()?;
    let mut app = open_trade(host)?;
    let slider = slider_at(&mut app, 90.)?;
    let range = *app
        .world()
        .get::<SliderRange>(slider)
        .ok_or("slider range")?;
    submit_trade(&mut app, &mut commands, 90)?;
    app.update();
    assert!(app.world().get::<InteractionDisabled>(slider).is_some());
    assert_eq!(
        app.world()
            .get::<SliderValue>(slider)
            .ok_or("slider value")?
            .0,
        90.
    );
    assert_eq!(
        *app.world()
            .get::<SliderRange>(slider)
            .ok_or("slider range")?,
        range
    );
    let thumb = app
        .world_mut()
        .query_filtered::<&Node, With<SliderThumb>>()
        .single(app.world())?;
    assert_eq!(thumb.left, percent(100. * range.thumb_position(90.)));
    Ok(())
}

fn slider_at(app: &mut App, value: f32) -> std::result::Result<Entity, Box<dyn std::error::Error>> {
    let slider = app
        .world_mut()
        .query_filtered::<Entity, With<bevy::ui_widgets::Slider>>()
        .single(app.world())?;
    app.world_mut().trigger(bevy::ui_widgets::ValueChange {
        source: slider,
        value,
        is_final: true,
    });
    app.update();
    assert_eq!(
        app.world()
            .get::<bevy::ui_widgets::SliderValue>(slider)
            .ok_or("slider value")?
            .0,
        value
    );
    Ok(slider)
}
