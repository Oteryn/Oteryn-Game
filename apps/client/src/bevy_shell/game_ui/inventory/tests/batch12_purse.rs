//! The store inbox behind the button in the corner of the worn items, over the whole client.
use super::super::view::WidgetButton;
use crate::{
    bevy_shell::{
        click_harness::{Client, SIZES, TestResult, scenario},
        ui::window_layout::WindowLayer,
    },
    combat_input::PlayCommand,
};
use bevy::prelude::*;
use oteryn_client_runtime::{
    cyclopedia_character::items::{Page, Row},
    raw_feature::{CommandStatus, GatedCommandResult},
};

fn purse(app: &mut App) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &WidgetButton)>()
        .iter(world)
        .find_map(|(entity, button)| (*button == WidgetButton::Purse).then_some(entity))
}

/// The window of the store inbox; the toolbar has a "Store Inbox" caption of its own.
fn window(app: &mut App) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &WindowLayer)>()
        .iter(world)
        .find_map(|(entity, layer)| (layer.0 == "store_inbox").then_some(entity))
}

/// The texts inside the window of the store inbox.
fn texts(app: &mut App) -> Vec<String> {
    let Some(window) = window(app) else {
        return Vec::new();
    };
    let world = app.world();
    let mut found = Vec::new();
    let mut open = vec![window];
    while let Some(entity) = open.pop() {
        if let Some(text) = world.get::<Text>(entity) {
            found.push(text.0.clone());
        }
        if let Some(children) = world.get::<Children>(entity) {
            open.extend(children.iter());
        }
    }
    found
}

#[test]
fn the_store_inbox_button_asks_for_the_items_and_shows_the_ones_in_the_inbox() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = Client::new(size, |_, outbox| {
                outbox.bevy_cyclopedia_initialize(true, false, false);
                Ok(())
            })?;
            assert_eq!(
                window(&mut client.app),
                None,
                "{size:?}: open before the click"
            );
            client.click("the store inbox button", purse)?;
            client.wait("the window", |app| {
                texts(app).iter().any(|text| text == "Store Inbox")
            })?;
            // The combat statistics are asked for at login, before the click.
            let asked = loop {
                let command = client
                    .outbox
                    .poll_cyclopedia_command(&mut client.commands)?;
                if !matches!(command, PlayCommand::SkillsCombat(_)) {
                    break command;
                }
            };
            let PlayCommand::Feature(asked) = asked else {
                return Err(format!("{size:?}: not a request for the items: {asked:?}").into());
            };
            // The first page of the character's items.
            assert_eq!(
                (asked.capability, asked.kind, asked.payload),
                (199, 388, vec![130, 0, 0])
            );
            // Counts of the backpack, the depot, the stash and the inbox.
            let row = |definition: &str, quantities| Row {
                definition: definition.into(),
                quantities,
            };
            let page = Page {
                offset: 0,
                total: 2,
                rows: vec![
                    row("oteryn:item/test-01", [5, 0, 0, 7]),
                    row("oteryn:item/test-02", [3, 0, 0, 0]),
                ],
            };
            client.outbox.bevy_cyclopedia_result(&GatedCommandResult {
                command_id: 1,
                server_sequence: 1,
                status: CommandStatus::Accepted,
                payload: page.encode().map_err(|error| format!("{error:?}"))?,
            });
            client.wait("the item in the inbox", |app| {
                texts(app)
                    .iter()
                    .any(|text| text == "oteryn:item/test-01 × 7")
            })?;
            assert!(
                !texts(&mut client.app)
                    .iter()
                    .any(|text| text.contains("test-02")),
                "{size:?}: an item that is not in the inbox"
            );
        }
        Ok(())
    })
}
