//! The round sign at the end of a row; its tooltip explains the option.
use super::*;
use crate::bevy_shell::{
    hints::{Hint, HintAlways},
    ui::sheet,
};

/// A line with an editor or a caption and the sign at its right end.
fn line(commands: &mut Commands) -> Entity {
    commands
        .spawn(sheet::styled(
            "options.help.line",
            Node {
                display: Display::Grid,
                grid_template_columns: vec![GridTrack::flex(1.), GridTrack::px(12.)],
                ..default()
            },
        ))
        .id()
}

pub(super) fn wrap(commands: &mut Commands, id: &str, editor: Entity) -> Entity {
    let line = line(commands);
    let sign = sign(commands, id, Val::ZERO);
    commands.entity(line).add_children(&[editor, sign]);
    line
}

/// The caption of a list that is no row, with its sign.
pub(in super::super) fn heading(
    commands: &mut Commands,
    parent: Entity,
    skins: &Skins,
    text: &str,
    id: &str,
) {
    let line = line(commands);
    section::label(commands, line, skins, text);
    let sign = sign(commands, id, Val::ZERO);
    commands.entity(line).add_child(sign);
    commands.entity(parent).add_child(line);
}

/// The sign of an option, `gap` away from what stands on its left.
pub(in super::super) fn sign(commands: &mut Commands, id: &str, gap: Val) -> Entity {
    let sign = crate::bevy_shell::game_ui::parts::help_sign(commands, gap);
    commands.entity(sign).try_insert((
        bevy::picking::hover::Hovered::default(),
        Hint(localized(metadata::help(id)).to_owned()),
        HintAlways,
        Name::new(format!("{id}.help")),
    ));
    sign
}
