//! The links of the login page, clicked with the mouse: each one asks the player's browser for
//! its own page of the Platform that the connection settings name.
use super::*;
use crate::bevy_shell::click_harness::options_page::named;
use bevy::ui_widgets::Button;

/// "Utwórz konto" stands below the form, in the help window and in the account menu.
#[derive(Clone, Copy, PartialEq)]
enum Place {
    Form,
    Help,
    Menu,
}

fn place(world: &World, button: Entity) -> Place {
    let mut current = Some(button);
    while let Some(entity) = current {
        if world
            .get::<super::super::super::help::HelpMenu>(entity)
            .is_some()
        {
            return Place::Menu;
        }
        current = world.get::<ChildOf>(entity).map(ChildOf::parent);
    }
    if world.get::<LoginControl>(button).is_some() {
        Place::Form
    } else {
        Place::Help
    }
}

fn link(app: &mut App, caption: &str, wanted: Place) -> Option<Entity> {
    let world = app.world_mut();
    let texts: Vec<Entity> = world
        .query::<(Entity, &Text, &InheritedVisibility, &ComputedNode)>()
        .iter(world)
        .filter(|(_, text, visible, node)| {
            text.0 == caption && visible.get() && node.size().cmpgt(Vec2::ZERO).all()
        })
        .map(|(entity, ..)| entity)
        .collect();
    texts.into_iter().find_map(|text| {
        let mut current = text;
        while world.get::<Button>(current).is_none() {
            current = world.get::<ChildOf>(current)?.parent();
        }
        (place(world, current) == wanted).then_some(current)
    })
}

#[test]
fn every_link_of_the_login_page_opens_its_own_platform_page() -> TestResult {
    with_recorded_browser(|root| {
        let stack = Stack::start_training()?;
        let saved = settings(&stack, &stack);
        let mut client = login_screen(root, &saved)?;
        // The Platform has its pages in Polish and in English.
        let language = match oteryn_client_ui::localization::current().code() {
            "pl" => "pl",
            _ => "en",
        };
        let platform = saved.platform_url.trim_end_matches('/');
        assert!(platform.starts_with("https://"), "{platform}");
        for (caption, at, path) in [
            ("Utwórz konto", Place::Form, "register"),
            ("Utwórz konto", Place::Help, "register"),
            ("Pomoc techniczna", Place::Menu, "support/tickets"),
            ("Polityka plików cookie", Place::Menu, "legal/cookies"),
            ("Utwórz konto", Place::Menu, "register"),
        ] {
            if at != Place::Form {
                client.click("the help button", |app| named(app, "login.toggle_top_bar"))?;
            }
            if at == Place::Menu {
                for step in ["O kliencie", "Pomoc techniczna i konto"] {
                    client.click(step, |app| button_captioned(app, step))?;
                }
            }
            client.click(caption, |app| link(app, caption, at))?;
            let page = sign_in_page(&mut client, root)?;
            assert_eq!(page, format!("{platform}/{language}/{path}"), "{caption}");
        }
        stack.finish();
        Ok(())
    })
}
