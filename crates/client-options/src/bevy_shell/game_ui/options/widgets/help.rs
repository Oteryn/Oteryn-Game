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

/// A sign of 12 pixels with an "i" in it, `gap` away from what stands on its left.
pub(in super::super) fn sign(commands: &mut Commands, id: &str, gap: Val) -> Entity {
    let ink = Color::srgb_u8(192, 192, 192);
    let sign = commands
        .spawn((
            bevy::picking::hover::Hovered::default(),
            Hint(localized(metadata::help(id)).to_owned()),
            HintAlways,
            Name::new(format!("{id}.help")),
            sheet::styled_as(
                "options.help.sign",
                Node {
                    border_radius: BorderRadius::MAX,
                    align_self: AlignSelf::Center,
                    margin: UiRect::left(gap),
                    ..default()
                },
            ),
            BorderColor::all(ink),
            sheet::background("options.help.sign"),
        ))
        .id();
    for (top, height) in [(1., 1.), (3., 5.)] {
        commands.spawn((
            sheet::styled(
                "options.help.sign.mark",
                Node {
                    top: px(top),
                    height: px(height),
                    ..default()
                },
            ),
            BackgroundColor(ink),
            Pickable::IGNORE,
            ChildOf(sign),
        ));
    }
    sign
}
