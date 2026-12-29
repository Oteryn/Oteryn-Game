//! The generic feature forms under the player's pointer, on the whole client.
use super::{Control, FormWindow};
use bevy::prelude::*;

mod every_form;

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
