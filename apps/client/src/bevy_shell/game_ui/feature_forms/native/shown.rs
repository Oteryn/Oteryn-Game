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
    lines
}
