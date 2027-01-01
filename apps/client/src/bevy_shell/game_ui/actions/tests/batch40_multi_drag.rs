//! Buttons of the bar dragged into the open multi-action window, over the whole client.
use super::*;
use crate::{
    bevy_shell::click_harness::{
        Client, SIZES, TestResult, player_keys::button_captioned, scenario,
    },
    play::BarAction,
};
use editor::multi_slots::{Place, PlaceText};

fn text(words: &str) -> BarAction {
    BarAction::Text {
        text: words.into(),
        send_automatically: true,
    }
}

fn place(index: usize) -> impl Fn(&mut App) -> Option<Entity> {
    move |app| {
        let world = app.world_mut();
        world
            .query::<(Entity, &Place)>()
            .iter(world)
            .find_map(|(entity, place)| (place.0 == index).then_some(entity))
    }
}

/// The words the player reads in the three places.
fn places(app: &mut App) -> Vec<String> {
    let world = app.world_mut();
    let mut words: Vec<(usize, String)> = world
        .query::<(&PlaceText, &Text)>()
        .iter(world)
        .map(|(place, text)| (place.0, text.0.clone()))
        .collect();
    words.sort_unstable();
    words.into_iter().map(|(_, text)| text).collect()
}

/// The multi-action window of the third button; the first two buttons have words.
fn opened(size: [u32; 2]) -> TestResult<Client> {
    opened_with(size, ["exura", "exiva"])
}

/// The same with these words on the first two buttons.
fn opened_with(size: [u32; 2], words: [&str; 2]) -> TestResult<Client> {
    let mut client = Client::new(size, |owner, _| {
        let actions = &mut owner.settings.preferences.bar_actions.0;
        for (slot, words) in words.into_iter().enumerate() {
            actions.insert(slot, text(words));
        }
        Ok(())
    })?;
    client.player_right_click("slot 3", |app| slot(app, 2).ok())?;
    client.click("Assign Multi-Action", |app| {
        button_captioned(app, "Assign Multi-Action")
    })?;
    client.wait("three empty places", |app| {
        places(app) == ["Empty", "Empty", "Empty"]
    })?;
    Ok(client)
}

fn drag_button(client: &mut Client, from: usize, to: usize) -> TestResult {
    client.drag(
        ("the button of the bar", |app| slot(app, from).ok()),
        ("the place in the window", place(to)),
    )
}

fn action(client: &Client, slot: usize) -> TestResult<Option<BarAction>> {
    let snapshot = client.link()?.slot_snapshot(slot);
    Ok(snapshot.and_then(|snapshot| snapshot.action))
}

#[test]
fn buttons_dragged_into_the_window_are_ordered_and_moved_when_saved() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = opened(size)?;
            drag_button(&mut client, 0, 0)?;
            client.wait("the first action", |app| {
                places(app) == ["exura", "Empty", "Empty"]
            })?;
            drag_button(&mut client, 1, 1)?;
            client.wait("both actions", |app| {
                places(app) == ["exura", "exiva", "Empty"]
            })?;
            client.drag(("place II", place(1)), ("place I", place(0)))?;
            client.wait("the other order", |app| {
                places(app) == ["exiva", "exura", "Empty"]
            })?;
            assert_eq!(action(&client, 0)?, Some(text("exura")), "not saved yet");

            client.option_press("Multiaction", |app| button_captioned(app, "Multiaction"))?;
            client.wait("the closed window", |app| {
                !app.world().resource::<editor::EditorState>().active()
            })?;
            let actions = vec![text("exiva"), text("exura")];
            assert_eq!(action(&client, 2)?, Some(BarAction::Multi { actions }));
            assert_eq!(action(&client, 0)?, None);
            assert_eq!(action(&client, 1)?, None);
        }
        Ok(())
    })
}

#[test]
fn a_button_whose_action_left_the_window_stays_on_the_bar() -> TestResult {
    scenario(|| {
        // Both buttons say the same, so only the place tells whose action is saved.
        let mut client = opened_with(SIZES[0], ["exura", "exura"])?;
        drag_button(&mut client, 0, 0)?;
        drag_button(&mut client, 1, 1)?;
        client.wait("both actions", |app| {
            places(app) == ["exura", "exura", "Empty"]
        })?;
        client.option_press("Remove II", |app| button_captioned(app, "Remove II"))?;
        client.wait("one action", |app| {
            places(app) == ["exura", "Empty", "Empty"]
        })?;
        client.option_press("Multiaction", |app| button_captioned(app, "Multiaction"))?;
        client.wait("the closed window", |app| {
            !app.world().resource::<editor::EditorState>().active()
        })?;
        assert_eq!(action(&client, 0)?, None);
        assert_eq!(action(&client, 1)?, Some(text("exura")), "not in a place");
        Ok(())
    })
}

#[test]
fn a_closed_window_leaves_the_dragged_button_on_the_bar() -> TestResult {
    scenario(|| {
        let mut client = opened(SIZES[0])?;
        drag_button(&mut client, 0, 0)?;
        client.wait("the action", |app| {
            places(app) == ["exura", "Empty", "Empty"]
        })?;
        client.option_press("Close", |app| button_captioned(app, "Close"))?;
        client.wait("the closed window", |app| {
            !app.world().resource::<editor::EditorState>().active()
        })?;
        assert_eq!(action(&client, 0)?, Some(text("exura")));
        assert_eq!(action(&client, 2)?, None);
        // The button takes the pointer again as before.
        client.drag(
            ("the button", |app: &mut App| slot(app, 0).ok()),
            ("another button", |app: &mut App| slot(app, 3).ok()),
        )?;
        client.wait("the moved button", |app| {
            let owner = app.world().non_send::<HostOwner>();
            let link = owner.play.as_ref().map(|play| &play.link);
            let moved = link.and_then(|link| link.slot_snapshot(3));
            moved.is_some_and(|slot| slot.action == Some(text("exura")))
        })
    })
}
