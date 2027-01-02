//! A rebuilt container window keeps its place in the list.
use super::*;

fn body_scroll(app: &mut App, view: u8) -> Result<Entity> {
    let name = format!("inventory.container.{view}.body");
    app.world_mut()
        .query::<(Entity, &Name)>()
        .iter(app.world())
        .find_map(|(entity, value)| (value.as_str() == name).then_some(entity))
        .ok_or_else(|| name.into())
}

#[test]
fn a_rebuild_keeps_the_scroll_offset_of_a_container_window() -> Result {
    let (mut app, _commands, outbox) = app()?;
    let old = body_scroll(&mut app, 0)?;
    app.world_mut()
        .entity_mut(old)
        .insert(ScrollPosition(Vec2::new(0., 30.)));
    let mut changed = views()?;
    changed.views[1].entries = vec![tests::entry(21, 1)?];
    replace_views(&outbox, changed);
    app.update();
    let new = body_scroll(&mut app, 0)?;
    assert_eq!(old, new, "the window keeps its scrolled body");
    assert_eq!(
        app.world()
            .get::<ScrollPosition>(new)
            .map(|scroll| scroll.0),
        Some(Vec2::new(0., 30.))
    );
    Ok(())
}
