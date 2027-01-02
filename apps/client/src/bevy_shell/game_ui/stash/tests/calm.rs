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

/// Every control of the window with its place and whether it can be used.
fn controls(app: &mut App) -> Vec<(Entity, bool)> {
    let world = app.world_mut();
    let mut controls: Vec<_> = world
        .query_filtered::<(Entity, Has<bevy::ui::InteractionDisabled>), With<Control>>()
        .iter(world)
        .map(|(entity, disabled)| (entity, !disabled))
        .collect();
    controls.sort();
    controls
}

fn tile(app: &mut App, handle: [u8; 16]) -> Result<(Entity, bool), Box<dyn std::error::Error>> {
    let world = app.world_mut();
    Ok(world
        .query::<(Entity, &Row, Has<bevy::ui::InteractionDisabled>)>()
        .iter(world)
        .find_map(|(entity, row, disabled)| (row.0 == handle).then_some((entity, !disabled)))
        .ok_or("row")?)
}

#[test]
fn an_equal_stash_answer_keeps_every_control_and_a_new_one_only_the_same_rows() -> TestResult {
    let (mut app, _commands, outbox) = fixture()?;
    let before = controls(&mut app);
    let (apple, berry) = (tile(&mut app, [7; 16])?, tile(&mut app, [8; 16])?);
    assert!(apple.1 && berry.1);

    click(&mut app, Kind::Refresh)?;
    app.update();
    assert_eq!(tile(&mut app, [7; 16])?, (apple.0, false), "it waits");
    let waiting: Vec<_> = controls(&mut app)
        .iter()
        .map(|(entity, _)| *entity)
        .collect();
    let drawn: Vec<_> = before.iter().map(|(entity, _)| *entity).collect();
    assert_eq!(waiting, drawn, "the question drew the window again");

    outbox.bevy_stash_result(&reply());
    app.update();
    app.update();
    assert_eq!(controls(&mut app), before, "the answer drew it again");

    click(&mut app, Kind::Refresh)?;
    app.update();
    let mut changed = reply();
    changed.reply.rows.first_mut().ok_or("row")?.quantity = 31;
    outbox.bevy_stash_result(&changed);
    app.update();
    app.update();
    assert_eq!(shows(&mut app, "31"), 1);
    assert_eq!(shows(&mut app, "32"), 0);
    assert_eq!(tile(&mut app, [8; 16])?, berry, "this row did not change");
    // The kept row still answers a click.
    click(&mut app, Kind::Row(1))?;
    assert!(app.world().resource::<State>().amount.is_some());
    Ok(())
}
