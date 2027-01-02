//! The generic feature forms under the player's pointer, on the whole client.
use super::{Control, Field, FormWindow};
use crate::bevy_shell::{
    click_harness::{Client, TestResult},
    game_ui::{live_client_tests::texts, parts::Cell},
};
use bevy::{prelude::*, ui::InteractionDisabled};

mod account_friends;
mod achievements;
mod arena;
mod batch29_cast;
mod batch29_hireling;
mod batch29_hotkeys;
mod batch29_memorial;
mod batch29_premium;
mod batch29_spells;
mod batch30_communication;
mod batch30_guild_guests;
mod batch30_guild_pages;
mod batch30_party_chat;
mod batch30_sanctions;
mod batch32_animus;
mod batch32_podium;
mod batch32_public_channels;
mod batch32_raids;
mod batch32_rotation;
mod batch34_status;
mod batch36_picked;
mod boss_difficulty;
mod boss_rewards;
mod channels;
mod character;
mod cooldowns;
mod effects;
mod every_form;
mod exiva;
mod friend_settings;
mod furniture;
mod guild;
mod guild_bank;
mod guild_founding;
mod guild_tabs;
mod guild_war;
mod guildhall;
mod items;
mod move_out;
mod titles;
mod tracked;
mod welcome_back;

/// A UUIDv7 of this byte.
const fn id(marker: u8) -> [u8; 16] {
    let mut bytes = [marker; 16];
    bytes[6] = 0x70;
    bytes[8] = 0x80;
    bytes
}

/// The identifier as a player types it.
fn typed(id: [u8; 16]) -> String {
    id.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The input field of this number in the shown form.
fn field(app: &mut App, wanted: usize) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Field)>()
        .iter(world)
        .find_map(|(entity, field)| (field.0 == wanted).then_some(entity))
}

/// The root node of the shown form.
fn window(app: &mut App) -> Option<Entity> {
    let shown = app.world().resource::<FormWindow>().shown.as_ref()?;
    Some(shown.root)
}

/// The button of this number in the shown form; `None` is Close.
fn button(app: &mut App, action: Option<usize>) -> Option<Entity> {
    let root = window(app)?;
    let world = app.world_mut();
    world
        .query::<(Entity, &Control)>()
        .iter(world)
        .find_map(|(entity, control)| {
            (control.root == root && control.action == action).then_some(entity)
        })
}

/// The button of the shown form that reads this.
fn captioned(app: &mut App, caption: &str) -> Option<Entity> {
    let root = window(app)?;
    let world = app.world_mut();
    let buttons: Vec<Entity> = world
        .query::<(Entity, &Control)>()
        .iter(world)
        .filter_map(|(entity, control)| (control.root == root).then_some(entity))
        .collect();
    buttons
        .into_iter()
        .find(|button| texts(world, *button) == caption)
}

/// Clicks the window's own small button that reads this; it sends nothing.
fn press_own(client: &mut Client, caption: &str) -> TestResult {
    client.option_press(caption, |app| {
        let root = window(app)?;
        let world = app.world_mut();
        let buttons: Vec<Entity> = world
            .query_filtered::<Entity, (With<bevy::ui_widgets::Button>, Without<Control>)>()
            .iter(world)
            .collect();
        buttons.into_iter().find(|button| {
            let mut above = Some(*button);
            while let Some(entity) = above {
                if entity == root {
                    return texts(world, *button) == caption;
                }
                above = world.get::<ChildOf>(entity).map(ChildOf::parent);
            }
            false
        })
    })
}

/// Clicks the button of the shown form that reads this.
fn press(client: &mut Client, caption: &str) -> TestResult {
    client.option_press(caption, |app| captioned(app, caption))
}

/// Waits until the page button that reads this is enabled, or disabled at the end of the list.
fn turns(client: &mut Client, caption: &str, enabled: bool) -> TestResult {
    client.wait(&format!("{caption} enabled: {enabled}"), |app| {
        captioned(app, caption).is_some_and(|button| {
            app.world().get::<InteractionDisabled>(button).is_none() == enabled
        })
    })
}

/// Waits until the shown window tells these lines, in this order; the cells of a row have bars
/// between them.
fn shows(client: &mut Client, lines: &[&str]) -> TestResult {
    let mut last = Vec::new();
    let read = client.wait("the window's lines", |app| {
        last = super::shown_lines(app.world());
        let mut found = last.iter();
        lines.iter().all(|line| found.any(|shown| shown == line))
    });
    read.map_err(|error| format!("{error}: {lines:?} are not in\n{}", last.join("\n")).into())
}

/// Types over the field of this number in the shown form.
fn fill(client: &mut Client, number: usize, text: &str) -> TestResult {
    client.option_type(&format!("field {number}"), |app| field(app, number), text)
}

/// The row of the shown window's lists that reads this.
fn row(app: &mut App, part: &str) -> Option<Entity> {
    let root = window(app)?;
    let world = app.world_mut();
    let cells: Vec<Entity> = world
        .query_filtered::<Entity, With<Cell>>()
        .iter(world)
        .collect();
    cells.into_iter().find(|cell| {
        let mut above = Some(*cell);
        while let Some(entity) = above {
            if entity == root {
                return texts(world, *cell).contains(part);
            }
            above = world.get::<ChildOf>(entity).map(ChildOf::parent);
        }
        false
    })
}

/// Clicks the row that reads this.
fn pick(client: &mut Client, part: &str) -> TestResult {
    client.option_press(part, |app| row(app, part))
}

/// Waits until the row of this name shows these cells.
fn row_reads(client: &mut Client, name: &str, cells: &[&str]) -> TestResult {
    client.wait(&format!("{name}: {cells:?}"), |app| {
        row(app, name).is_some_and(|row| {
            let shown = texts(app.world(), row);
            cells.iter().all(|cell| shown.contains(cell))
        })
    })
}

/// The shown window lies inside the client, and none of its buttons is cut.
fn fits(client: &mut Client, width: f32) -> TestResult {
    let panel = |app: &mut App| Some(app.world().resource::<FormWindow>().shown.as_ref()?.panel);
    let (entity, place) = client.shown("the window", panel)?;
    // In UI pixels: the client draws them smaller in a small window.
    let node = client.app.world().get::<ComputedNode>(entity);
    let scale = node.ok_or("a laid out window")?.inverse_scale_factor();
    let found = place.width() * scale;
    assert!(
        (found - width).abs() < 1.5,
        "{found} pixels wide instead of {width}"
    );
    let count = client
        .app
        .world()
        .resource::<FormWindow>()
        .shown
        .as_ref()
        .map_or(0, |shown| shown.layout.buttons.len());
    for action in (0..count).map(Some).chain([None]) {
        client.shown("a button", |app| button(app, action))?;
    }
    Ok(())
}

/// Waits until the shown form reads this.
fn reads(client: &mut Client, part: &str) -> TestResult {
    let shown = |app: &mut App| window(app).map(|root| texts(app.world(), root));
    let read = client.wait(part, |app| {
        shown(app).is_some_and(|text| text.contains(part))
    });
    read.map_err(|error| {
        let text = shown(&mut client.app).unwrap_or_else(|| "no form".to_owned());
        format!("{error}; the form shows\n{text}").into()
    })
}
