//! The default toolbar under a real pointer in the whole client.
use super::{
    Manager,
    grid::{ControlButton, DEFAULT},
};
use crate::{
    bevy_shell::{
        click_harness::{Client, SIZES, TestResult, scenario},
        gameplay_dialogs::Reply,
        owner::HostOwner,
        ui::window_layout::WindowLayer,
    },
    combat_input::PlayCommand,
};
use bevy::prelude::*;

mod batch13_scale;
mod batch26_default_keys;
mod batch26_every_button;
mod batch33_manage;
mod batch36_right_click;

/// The fixed column's buttons, always beside the configurable grid.
const FIXED: [&str; 4] = ["Store", "Options", "Logout", "Manage"];

fn find(app: &mut App, wanted: &str) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &ControlButton)>()
        .iter(world)
        .find_map(|(entity, button)| {
            let id = match button {
                ControlButton::Grid(control) => control.id(),
                ControlButton::Extra(extra) => extra.id(),
                ControlButton::Store => "Store",
                ControlButton::Options => "Options",
                ControlButton::Logout => "Logout",
                ControlButton::Manage => "Manage",
            };
            (id == wanted).then_some(entity)
        })
}

#[test]
fn every_default_button_is_reachable_by_the_pointer() -> TestResult {
    scenario(|| {
        let mut faults = Vec::new();
        for size in SIZES {
            let mut client = Client::new(size, |_, _| Ok(()))?;
            for id in DEFAULT.iter().copied().chain(FIXED) {
                if let Err(fault) = client.reach(id, |app| find(app, id)) {
                    faults.push(fault.to_string());
                }
            }
        }
        if faults.is_empty() {
            Ok(())
        } else {
            Err(faults.join("\n").into())
        }
    })
}

#[test]
fn store_click_opens_the_store_window() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = Client::new(size, |_, _| Ok(()))?;
            assert!(!client.link()?.store_panel().open);
            client.click("Store", |app| find(app, "Store"))?;
            assert!(client.link()?.store_panel().open);
            client.shown("the store window", |app| {
                let world = app.world_mut();
                world
                    .query::<(Entity, &WindowLayer)>()
                    .iter(world)
                    .find_map(|(entity, layer)| (layer.0 == "store").then_some(entity))
            })?;
        }
        Ok(())
    })
}

#[test]
fn options_and_manage_clicks_open_their_windows() -> TestResult {
    scenario(|| {
        let mut client = Client::new(SIZES[0], |_, _| Ok(()))?;
        client.click("Manage", |app| find(app, "Manage"))?;
        assert!(client.app.world().resource::<Manager>().open);

        let mut client = Client::new(SIZES[0], |_, _| Ok(()))?;
        assert!(!client.app.world().non_send::<HostOwner>().modal_active());
        client.click("Options", |app| find(app, "Options"))?;
        assert!(client.app.world().non_send::<HostOwner>().modal_active());
        Ok(())
    })
}

#[test]
fn logout_click_and_confirmation_click_queue_the_logout() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = Client::new(size, |_, _| Ok(()))?;
            client.click("Logout", |app| find(app, "Logout"))?;
            let confirm = |app: &mut App| {
                let world = app.world_mut();
                world
                    .query::<(Entity, &Reply)>()
                    .iter(world)
                    .find_map(|(entity, reply)| reply.confirms_logout().then_some(entity))
            };
            client.shown("the logout confirmation", confirm)?;
            while let Ok(command) = client.commands.try_recv() {
                assert_ne!(command, PlayCommand::Logout, "sent before the confirmation");
            }
            client.click("the logout confirmation", confirm)?;
            client.command("logout", |command| {
                (command == PlayCommand::Logout).then_some(())
            })?;
        }
        Ok(())
    })
}
