//! Reaches a control of the window the way its parts report the player's input.
use super::*;
use bevy::ui::Checked;

pub(super) fn control(app: &mut App, kind: impl Fn(Kind) -> bool) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Control)>()
        .iter(world)
        .find(|(_, control)| kind(control.kind))
        .map(|(entity, _)| entity)
}

/// Activates the control. A weapon is a cell of the list, an answer comes from the question box
/// and the slots are on the second page.
pub(super) fn click(app: &mut App, kind: impl Fn(Kind) -> bool) -> Result {
    if let Some(entity) = control(app, &kind) {
        app.world_mut().trigger(Activate { entity });
        return Ok(());
    }
    let state = app.world().resource::<State>();
    let window = state.window.as_ref().ok_or("the window")?;
    let (root, list) = (window.root, window.list());
    if let Some(row) = state.order.iter().position(|row| kind(Kind::Weapon(*row))) {
        app.world_mut().trigger(ValueChange {
            source: list,
            value: row,
            is_final: true,
        });
        return Ok(());
    }
    let answer = [
        (Kind::SaveClose, true),
        (Kind::DiscardClose, false),
        (Kind::Shape(Intent::ConfirmClear), true),
    ]
    .into_iter()
    .find_map(|(answer, yes)| kind(answer).then_some(yes));
    if let Some(yes) = answer {
        state.question.as_ref().ok_or("the question")?;
        app.world_mut().trigger(parts::Answer { owner: root, yes });
        return Ok(());
    }
    if state.page == Page::Shaping {
        return Err("the control".into());
    }
    show_shaping(app)?;
    let entity = control(app, &kind).ok_or("the control")?;
    app.world_mut().trigger(Activate { entity });
    Ok(())
}
pub(super) fn show_shaping(app: &mut App) -> Result {
    let entity =
        control(app, |kind| kind == Kind::Page(Page::Shaping)).ok_or("the Shaping button")?;
    app.world_mut().trigger(Activate { entity });
    app.update();
    Ok(())
}

/// Whether the control looks chosen.
pub(super) fn chosen(app: &mut App, kind: impl Fn(Kind) -> bool) -> bool {
    control(app, kind).is_some_and(|entity| app.world().get::<Checked>(entity).is_some())
}
/// Whether the window shows this line.
pub(super) fn says(app: &mut App, line: &str) -> bool {
    texts(app)
        .iter()
        .any(|text| text.lines().any(|shown| shown == line))
}
/// The values of all bars.
pub(super) fn bars(app: &mut App) -> Vec<(u64, u64)> {
    let world = app.world_mut();
    world
        .query::<&parts::Progress>()
        .iter(world)
        .map(|bar| (bar.value, bar.max))
        .collect()
}
