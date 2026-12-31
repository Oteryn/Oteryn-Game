//! What the shown window tells the player, for a test client without a layout, which draws no rows.
use super::*;

/// The caption, the texts and the answer, and each row of the lists with a bar between its cells.
pub(in crate::bevy_shell::game_ui) fn shown_lines(world: &World) -> Vec<String> {
    let Some(shown) = world.resource::<FormWindow>().shown.as_ref() else {
        return Vec::new();
    };
    let mut lines = vec![title(shown.layout.title).to_owned()];
    if let Some((root, model)) = &world.resource::<State>().drawn
        && *root == shown.root
    {
        lines.extend(model.texts.iter().cloned());
        let rows = model.lists.iter().flatten();
        lines.extend(rows.map(|row| row.cells.join(" | ")));
        lines.extend(model.status.lines().map(str::to_owned));
    }
    if let Some(services) = world.get_resource::<super::super::services::Native>() {
        lines.extend(services.lines());
    }
    lines
}

/// Picks a row of list `list`, as a press on the row does; false without such a list.
pub(in crate::bevy_shell::game_ui) fn choose_row(app: &mut App, list: usize, row: usize) -> bool {
    let source = app
        .world_mut()
        .query::<(Entity, &Rows)>()
        .iter(app.world())
        .find_map(|(entity, rows)| (rows.list == list).then_some(entity));
    if let Some(source) = source {
        app.world_mut().trigger(ValueChange {
            source,
            value: row,
            is_final: true,
        });
    }
    source.is_some()
}
