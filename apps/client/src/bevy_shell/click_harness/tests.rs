//! The harness itself must refuse the buttons a player could not press.
use super::*;
use bevy::ui_widgets::{Activate, Button, Checkbox, ValueChange};

#[derive(Resource, Default)]
struct Clicks(usize);

fn node(left: f32, top: f32, size: f32) -> Node {
    Node {
        position_type: PositionType::Absolute,
        left: px(left),
        top: px(top),
        width: px(size),
        height: px(size),
        ..default()
    }
}

fn button(client: &mut Client, node: Node) -> Entity {
    client
        .app
        .world_mut()
        .spawn((Button, node, GlobalZIndex(9000)))
        .observe(|_: On<Activate>, mut clicks: ResMut<Clicks>| clicks.0 += 1)
        .id()
}

#[test]
fn only_a_visible_uncovered_button_inside_the_window_is_clicked() -> TestResult {
    scenario(|| {
        let mut client = Client::new(SIZES[0], |_, _| Ok(()))?;
        client.app.init_resource::<Clicks>();
        let open = button(&mut client, node(100., 100., 40.));
        client.click("the open button", |_| Some(open))?;
        assert_eq!(client.app.world().resource::<Clicks>().0, 1);

        let empty = button(&mut client, node(200., 100., 0.));
        let outside = button(&mut client, node(-20., 100., 40.));
        for (entity, reason) in [(empty, "has no size"), (outside, "is outside the window")] {
            let refused = client.click("the button", |_| Some(entity));
            assert!(refused.is_err_and(|error| error.to_string().contains(reason)));
        }

        client
            .app
            .world_mut()
            .spawn((Name::new("cover"), node(90., 90., 80.), GlobalZIndex(9001)));
        let covered = client.click("the open button", |_| Some(open));
        assert!(covered.is_err_and(|error| error.to_string().contains("by cover")));
        assert_eq!(client.app.world().resource::<Clicks>().0, 1);
        Ok(())
    })
}

/// Two mouse buttons share one button: only a whole left click activates it, and once.
#[test]
fn a_right_press_beside_a_left_click_neither_activates_nor_swallows_it() -> TestResult {
    scenario(|| {
        let mut client = Client::new(SIZES[0], |_, _| Ok(()))?;
        client.app.init_resource::<Clicks>();
        let open = button(&mut client, node(100., 100., 40.));
        let mut expected = 0;
        for right_first in [true, false] {
            client.hold_left_past_right("the open button", |_| Some(open), right_first)?;
            assert_eq!(
                client.app.world().resource::<Clicks>().0,
                expected,
                "the right release activated, right first: {right_first}"
            );
            client.release_left()?;
            expected += 1;
            for _ in 0..3 {
                assert_eq!(
                    client.app.world().resource::<Clicks>().0,
                    expected,
                    "the left click, right first: {right_first}"
                );
                client.app.update();
            }
        }
        Ok(())
    })
}

#[test]
fn enter_on_a_focused_button_or_checkbox_does_not_open_the_chat() -> TestResult {
    scenario(|| {
        let mut client = Client::new(SIZES[0], |_, _| Ok(()))?;
        client.app.init_resource::<Clicks>();
        let open = button(&mut client, node(100., 100., 40.));
        client.enter_on("the button", |_| Some(open))?;
        assert_eq!(client.app.world().resource::<Clicks>().0, 1);

        let check = client
            .app
            .world_mut()
            .spawn((Checkbox, node(200., 100., 40.), GlobalZIndex(9000)))
            .observe(|_: On<ValueChange<bool>>, mut clicks: ResMut<Clicks>| clicks.0 += 1)
            .id();
        client.enter_on("the checkbox", |_| Some(check))?;
        assert_eq!(client.app.world().resource::<Clicks>().0, 2);
        client.enter_opens_chat()
    })
}
