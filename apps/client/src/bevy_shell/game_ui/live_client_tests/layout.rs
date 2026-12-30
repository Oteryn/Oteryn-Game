//! What the tests of a window's layout ask: where its parts stand and which texts leave it.
use crate::bevy_shell::click_harness::TestResult;
use bevy::prelude::*;

/// A large client and the smallest one a window must fit into.
pub(in crate::bevy_shell) const SCREENS: [[u32; 2]; 2] = [[1444, 1328], [1024, 768]];

/// Where an entity is drawn, in pixels of the window.
pub(in crate::bevy_shell) fn place(world: &World, entity: Entity) -> Option<Rect> {
    let node = world.get::<ComputedNode>(entity)?;
    let place = world.get::<UiGlobalTransform>(entity)?;
    Some(Rect::from_center_size(place.translation, node.size()))
}

/// Whether `inner` lies in `outer`, up to half a pixel.
pub(in crate::bevy_shell) fn holds(outer: Rect, inner: Rect) -> bool {
    outer.min.cmple(inner.min + 0.5).all() && outer.max.cmpge(inner.max - 0.5).all()
}

/// The visible texts that leave the window.
pub(in crate::bevy_shell) fn cut(app: &mut App, window: Entity) -> TestResult<Vec<String>> {
    let world = app.world_mut();
    let outer = place(world, window).ok_or("window place")?;
    let texts: Vec<Entity> = world
        .query::<(Entity, &Text, &InheritedVisibility, &ComputedNode)>()
        .iter(world)
        .filter(|(_, text, seen, node)| !text.0.is_empty() && seen.get() && node.size().x > 0.)
        .map(|(entity, ..)| entity)
        .collect();
    let mut left = Vec::new();
    for text in texts {
        let mut above = Some(text);
        while let Some(entity) = above
            && entity != window
        {
            above = world.get::<ChildOf>(entity).map(ChildOf::parent);
        }
        if above.is_some()
            && !place(world, text).is_some_and(|inner| holds(outer, inner))
            && let Some(text) = world.get::<Text>(text)
        {
            left.push(text.0.clone());
        }
    }
    Ok(left)
}
