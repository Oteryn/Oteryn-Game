//! An answer changes what stands in the stash window and never the window itself.
use super::*;
use crate::bevy_shell::window_drag::DraggableDialog;

fn window(app: &mut App) -> Result<(Entity, Entity), Box<dyn std::error::Error>> {
    let root = app.world().resource::<State>().root.ok_or("no window")?;
    let world = app.world_mut();
    let frame = world
        .query_filtered::<(Entity, &ChildOf), With<DraggableDialog>>()
        .iter(world)
        .find_map(|(frame, parent)| (parent.parent() == root).then_some(frame))
        .ok_or("no frame")?;
    Ok((root, frame))
}

fn shows(app: &mut App, value: &str) -> usize {
    let world = app.world_mut();
    world
        .query::<&Text>()
        .iter(world)
        .filter(|text| text.0 == value)
        .count()
}

#[test]
fn an_answer_keeps_the_stash_window_and_shows_the_new_rows() -> TestResult {
    let (mut app, _commands, outbox) = fixture()?;
    let before = window(&mut app)?;
    assert_eq!(shows(&mut app, "32"), 1);
    click(&mut app, Kind::Refresh)?;
    assert_eq!(window(&mut app)?, before, "the question moved the window");
    let mut changed = reply();
    changed.reply.rows.first_mut().ok_or("row")?.quantity = 31;
    outbox.bevy_stash_result(&changed);
    app.update();
    assert_eq!(window(&mut app)?, before, "the answer moved the window");
    assert_eq!(shows(&mut app, "32"), 0);
    assert_eq!(shows(&mut app, "31"), 1);
    // One window with one content.
    let world = app.world_mut();
    let close = world
        .query::<&Control>()
        .iter(world)
        .filter(|control| control.kind == Kind::Close)
        .count();
    assert_eq!(close, 1);
    let labels = world
        .query::<&super::super::prices::Label>()
        .iter(world)
        .count();
    assert_eq!(labels, 1);
    Ok(())
}
