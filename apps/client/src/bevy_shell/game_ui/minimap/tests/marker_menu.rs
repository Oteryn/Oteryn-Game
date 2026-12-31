//! The menu of a right click on the minimap, against OTClient's `uiminimap.lua`.
use super::*;
use crate::bevy_shell::click_harness::{
    Client, SIZES, TestResult as ClientResult, options_page::named, scenario,
};
use crate::bevy_shell::{
    game_ui::hud_panes::{SidebarWidgets, float},
    ui::window_layout,
};
use bevy::input::{ButtonState, keyboard::Key};

fn image(app: &mut App) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query_filtered::<Entity, With<MiniImage>>()
        .iter(world)
        .next()
}

fn marks(client: &Client) -> ClientResult<usize> {
    let owner = client.app.world().non_send::<HostOwner>();
    let play = owner.play.as_ref().ok_or("play")?;
    Ok(play.view.satellite_map(|_, marks| marks.len()))
}

#[test]
fn a_right_click_creates_a_mark_and_a_second_one_deletes_it() -> ClientResult {
    scenario(|| {
        for size in SIZES {
            let root = tempfile::tempdir()?;
            let mut client = Client::new(size, |owner, _| {
                let play = owner.play.as_mut().ok_or("play")?;
                play.view.bind_test_minimap(root.path().to_owned());
                // The map stands on the player before the first click, as after a login.
                play.view
                    .navigate_minimap(crate::play::MinimapNavigation::Centre)?;
                Ok(())
            })?;
            client.player_right_click("the minimap", image)?;
            assert_eq!(client.menu_rows(), ["Create mark"]);
            assert!(
                named(&mut client.app, "Save mark").is_none(),
                "the window opened with the menu"
            );
            client.choose("Create mark")?;
            client.click("Save mark", |app| named(app, "Save mark"))?;
            client.wait("the closed window of the mark", |app| {
                named(app, "Save mark").is_none()
            })?;
            assert_eq!(marks(&client)?, 1);

            client.player_right_click("the mark", image)?;
            assert_eq!(client.menu_rows(), ["Delete mark", "Edit mark"]);
            client.choose("Delete mark")?;
            assert_eq!(marks(&client)?, 0);
            assert!(client.menu_rows().is_empty());
        }
        Ok(())
    })
}

/// The floating map in its window, where the window menu and Ctrl+wheel zoom also exist.
fn floating(client: &mut Client) -> ClientResult {
    client
        .app
        .world_mut()
        .resource_mut::<SidebarWidgets>()
        .toggle_region(float::MINIMAP);
    client.wait("the floating map", |app| {
        let world = app.world_mut();
        world
            .query::<&float::FloatRoot>()
            .iter(world)
            .any(|root| root.0 == float::MINIMAP)
    })
}

#[test]
fn a_floating_map_keeps_its_own_menu_and_its_own_ctrl_wheel() -> ClientResult {
    scenario(|| {
        let mut client = Client::new(SIZES[1], |_, _| Ok(()))?;
        floating(&mut client)?;
        client.player_right_click("the minimap", image)?;
        assert_eq!(client.menu_rows(), ["Create mark"]);
        assert!(
            named(&mut client.app, "window.menu").is_none(),
            "the zoom menu of the window opened as well"
        );
        for state in [ButtonState::Pressed, ButtonState::Released] {
            client.key(KeyCode::Escape, Key::Escape, state)?;
        }
        assert!(client.menu_rows().is_empty());

        let floor = |client: &Client| {
            let owner = client.app.world().non_send::<HostOwner>();
            owner.play.as_ref().map(|play| play.view.minimap_camera().2)
        };
        let zoom = |client: &Client| {
            let layouts = client
                .app
                .world()
                .resource::<window_layout::WindowLayouts>();
            layouts.0.get("minimap").map(|layout| layout.zoom)
        };
        let (before, size) = (floor(&client), zoom(&client));
        client.key(KeyCode::ControlLeft, Key::Control, ButtonState::Pressed)?;
        client.wheel_over("the minimap", image, 1.)?;
        client.key(KeyCode::ControlLeft, Key::Control, ButtonState::Released)?;
        assert_eq!(floor(&client), before.map(|floor| floor + 1));
        assert_eq!(zoom(&client), size, "the window zoomed as well");
        Ok(())
    })
}

#[test]
fn escape_closes_the_mark_window_without_a_mark() -> ClientResult {
    scenario(|| {
        let root = tempfile::tempdir()?;
        let mut client = Client::new(SIZES[0], |owner, _| {
            let play = owner.play.as_mut().ok_or("play")?;
            play.view.bind_test_minimap(root.path().to_owned());
            Ok(())
        })?;
        client.press_chord("Alt+Shift+M")?;
        client.wait("the mark window", |app| named(app, "Save mark").is_some())?;
        for state in [ButtonState::Pressed, ButtonState::Released] {
            client.key(KeyCode::Escape, Key::Escape, state)?;
        }
        client.wait("the closed mark window", |app| {
            named(app, "Save mark").is_none()
        })?;
        assert_eq!(marks(&client)?, 0);
        Ok(())
    })
}

#[test]
fn a_new_height_in_a_zoomed_map_follows_the_zoom() -> ClientResult {
    scenario(|| {
        let mut client = Client::new(SIZES[1], |_, _| Ok(()))?;
        floating(&mut client)?;
        client
            .app
            .world_mut()
            .resource_mut::<window_layout::WindowLayouts>()
            .0
            .get_mut("minimap")
            .ok_or("the layout of the map")?
            .zoom = 1.5;
        for _ in 0..3 {
            client.app.update();
        }
        // As the caption of a quest mark, which gets its height when the text comes.
        let map = image(&mut client.app).ok_or("map")?;
        let world = client.app.world_mut();
        let mut base = world
            .get_mut::<window_layout::Scaled>(map)
            .ok_or("base size")?;
        base.height = Some(40.);
        for _ in 0..2 {
            client.app.update();
        }
        let node = client.app.world().get::<Node>(map).ok_or("node")?;
        assert_eq!(node.height, px(60.));
        Ok(())
    })
}

#[test]
fn the_mark_window_speaks_polish() -> ClientResult {
    use oteryn_client_ui::localization::{Language, with_language};
    scenario(|| {
        with_language(Language::Pl, || -> ClientResult {
            let root = tempfile::tempdir()?;
            let mut client = Client::new(SIZES[0], |owner, _| {
                let play = owner.play.as_mut().ok_or("play")?;
                play.view.bind_test_minimap(root.path().to_owned());
                Ok(())
            })?;
            client.press_chord("Alt+Shift+M")?;
            for text in ["Znacznik mapy:", "Ikona:", "Zapisz znacznik", "Anuluj"] {
                client.option_reads(text)?;
            }
            Ok(())
        })
    })
}

#[test]
fn the_left_handed_mouse_marks_with_the_left_and_walks_with_the_right_button() -> ClientResult {
    scenario(|| {
        let root = tempfile::tempdir()?;
        let mut client = Client::new(SIZES[0], |owner, outbox| {
            outbox.bevy_target_walk_selected();
            let mut preferences = owner.settings.preferences.clone();
            preferences.controls.mouse = crate::play::MousePreset::LeftHanded;
            owner.settings.apply(preferences);
            let play = owner.play.as_mut().ok_or("play")?;
            play.view.bind_test_minimap(root.path().to_owned());
            play.view
                .navigate_minimap(crate::play::MinimapNavigation::Centre)?;
            Ok(())
        })?;
        client.player_right_click("the minimap", image)?;
        assert!(client.menu_rows().is_empty(), "the walk button marks");
        client.click("the minimap", image)?;
        assert_eq!(client.menu_rows(), ["Create mark"]);
        Ok(())
    })
}
