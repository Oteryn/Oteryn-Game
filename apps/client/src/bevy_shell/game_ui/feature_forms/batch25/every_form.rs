//! Every button of every generic form is reached and pressed with the pointer.
use super::super::{Control, FormWindow, Host, Summary, communication_caption, finish};
use super::{button, window};
use crate::{
    bevy_shell::click_harness::{Client, SIZES, TestResult, scenario},
    play::FeatureForm,
};
use bevy::prelude::*;

/// The buttons the window handed to the session, in the order of the clicks.
#[derive(Resource, Default)]
struct Requested(Vec<usize>);

/// Takes a pressed button before the session gets it, so that no form changes under the test.
fn take_request(mut window: ResMut<FormWindow>, mut requested: ResMut<Requested>) {
    if let Some((root, action)) = window.request.take()
        && window
            .shown
            .as_ref()
            .is_some_and(|shown| shown.root == root)
    {
        requested.0.push(action);
    }
}

/// The text of the button of this number.
fn caption(app: &mut App, action: Option<usize>) -> Option<String> {
    let entity = button(app, action)?;
    let world = app.world();
    let children = world.get::<Children>(entity)?;
    children
        .iter()
        .find_map(|child| Some(world.get::<Text>(child)?.0.clone()))
}

fn press_all(client: &mut Client, index: usize, form: FeatureForm) -> TestResult {
    client.link()?.bevy_feature_form_open(form);
    client.wait("the form shown", |app| {
        let state = app.world().resource::<FormWindow>();
        state
            .shown
            .as_ref()
            .is_some_and(|shown| matches!(shown.layout.host, Host::Window(at) if at == index))
    })?;
    let view = client.link()?.feature_form_view(form);
    let communication = view.title == "Communication lists";
    let root = window(&mut client.app).ok_or("no window")?;
    let world = client.app.world_mut();
    let mut drawn: Vec<Option<usize>> = world
        .query::<&Control>()
        .iter(world)
        .filter(|control| control.root == root)
        .map(|control| control.action)
        .collect();
    drawn.sort_unstable();
    let mut wanted = vec![None];
    wanted.extend((0..view.buttons.len()).map(Some));
    if drawn != wanted {
        return Err(format!("buttons {drawn:?} instead of {wanted:?}").into());
    }
    // A long server text scrolls inside the window and leaves the buttons where they show.
    let long: String = (1..=60).map(|line| format!("Line {line}\n")).collect();
    let world = client.app.world_mut();
    for mut text in world
        .query_filtered::<&mut Text, With<Summary>>()
        .iter_mut(world)
    {
        text.0.clone_from(&long);
    }
    for (action, source) in view.buttons.iter().copied().enumerate() {
        let read = caption(&mut client.app, Some(action)).unwrap_or_default();
        let localized = oteryn_client_ui::localization::tr(source);
        if read.is_empty() || (!communication && read != source && read != localized) {
            return Err(format!("button {action} reads {read:?} instead of {source:?}").into());
        }
        client.app.world_mut().resource_mut::<Requested>().0.clear();
        client.option_press(&read, |app| button(app, Some(action)))?;
        client.app.update();
        let requested = &client.app.world().resource::<Requested>().0;
        if *requested != [action] {
            return Err(format!("{read:?} asked for {requested:?} instead of {action}").into());
        }
    }
    let read = caption(&mut client.app, None).unwrap_or_default();
    if read != "Close" && read != communication_caption("Close") {
        return Err(format!("Close reads {read:?}").into());
    }
    client.option_press("Close", |app| button(app, None))?;
    client.wait("the form closed", |app| window(app).is_none())?;
    if client.link()?.feature_form_view(form).open {
        return Err("the session still holds the form open".into());
    }
    Ok(())
}

/// The forms are shared out among the tests, which run beside each other.
const PARTS: usize = 3;

fn press_every_form(size: [u32; 2], part: usize) -> TestResult {
    let mut client = Client::new(size, |_, _| Ok(()))?;
    client
        .app
        .init_resource::<Requested>()
        .add_systems(PostUpdate, take_request.before(finish));
    let mut faults = Vec::new();
    let forms = FeatureForm::all().iter().copied().enumerate();
    for (index, form) in forms.skip(part).step_by(PARTS) {
        let Err(fault) = press_all(&mut client, index, form) else {
            continue;
        };
        let link = client.link()?;
        faults.push(format!("{}: {fault}", form.title(link)));
        link.feature_form_close(form);
        client.wait("the faulty form gone", |app| window(app).is_none())?;
    }
    assert!(faults.is_empty(), "{}", faults.join("\n"));
    Ok(())
}

#[test]
fn every_button_of_every_form_is_pressed_in_a_small_window_part_1_of_3() -> TestResult {
    scenario(|| press_every_form(SIZES[0], 0))
}

#[test]
fn every_button_of_every_form_is_pressed_in_a_small_window_part_2_of_3() -> TestResult {
    scenario(|| press_every_form(SIZES[0], 1))
}

#[test]
fn every_button_of_every_form_is_pressed_in_a_small_window_part_3_of_3() -> TestResult {
    scenario(|| press_every_form(SIZES[0], 2))
}

#[test]
fn every_button_of_every_form_is_pressed_in_a_large_window_part_1_of_3() -> TestResult {
    scenario(|| press_every_form(SIZES[1], 0))
}

#[test]
fn every_button_of_every_form_is_pressed_in_a_large_window_part_2_of_3() -> TestResult {
    scenario(|| press_every_form(SIZES[1], 1))
}

#[test]
fn every_button_of_every_form_is_pressed_in_a_large_window_part_3_of_3() -> TestResult {
    scenario(|| press_every_form(SIZES[1], 2))
}
