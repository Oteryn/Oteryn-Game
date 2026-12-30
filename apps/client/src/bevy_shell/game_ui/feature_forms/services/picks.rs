//! What a player does with the lists, selectors and tabs of the native bodies, for the tests.
use super::{
    super::{
        super::{
            live_client_tests::texts,
            parts::{Cell, Combo},
        },
        Control, FormWindow,
    },
    Slot,
};
use crate::bevy_shell::click_harness::{Client, TestResult, options_page::named};
use bevy::{prelude::*, ui_widgets::Button};

/// The row in view that reads this line, in the list of this number.
pub(in super::super) fn row_of(app: &mut App, slot: usize, line: &str) -> Option<Entity> {
    let world = app.world_mut();
    let cells: Vec<(Entity, Entity)> = world
        .query::<(Entity, &Cell, &InheritedVisibility)>()
        .iter(world)
        .filter(|(_, cell, shown)| shown.get() && cell.index().is_some())
        .map(|(entity, cell, _)| (entity, cell.list()))
        .collect();
    cells.into_iter().find_map(|(entity, list)| {
        let here = world.get::<Slot>(list).is_some_and(|found| found.0 == slot);
        let reads = texts(world, entity).lines().any(|found| found == line);
        (here && reads).then_some(entity)
    })
}

/// Clicks the row that reads this line.
pub(in super::super) fn row(client: &mut Client, slot: usize, line: &str) -> TestResult {
    client.option_press(line, |app| row_of(app, slot, line))
}

fn combo(app: &mut App, slot: usize) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query_filtered::<(Entity, &Slot), With<Combo>>()
        .iter(world)
        .find_map(|(entity, found)| (found.0 == slot).then_some(entity))
}

/// Opens the selector of this number and clicks this option.
pub(in super::super) fn choose(client: &mut Client, slot: usize, option: &str) -> TestResult {
    client.wait(option, |app| {
        combo(app, slot)
            .and_then(|entity| app.world().get::<Combo>(entity))
            .is_some_and(|combo| combo.options.iter().any(|found| found == option))
    })?;
    client.option_press("the selector", |app| combo(app, slot))?;
    client.option_press(option, |app| {
        let menu = named(app, "Combo box menu")?;
        let world = app.world();
        descendant(world, menu, |entity| {
            world.get::<Button>(entity).is_some() && texts(world, entity) == option
        })
    })
}

/// Clicks the tab of the shown form that reads this.
pub(in super::super) fn tab(client: &mut Client, caption: &str) -> TestResult {
    client.option_press(caption, |app| {
        let world = app.world();
        let root = world.resource::<FormWindow>().shown.as_ref()?.root;
        descendant(world, root, |entity| {
            world.get::<Button>(entity).is_some()
                && world.get::<Control>(entity).is_none()
                && texts(world, entity) == caption
        })
    })
}

/// The first entity below this one, or itself, that fits.
fn descendant(world: &World, root: Entity, fits: impl Fn(Entity) -> bool) -> Option<Entity> {
    let mut open = vec![root];
    while let Some(entity) = open.pop() {
        if fits(entity) {
            return Some(entity);
        }
        if let Some(children) = world.get::<Children>(entity) {
            open.extend(children.iter().rev());
        }
    }
    None
}
