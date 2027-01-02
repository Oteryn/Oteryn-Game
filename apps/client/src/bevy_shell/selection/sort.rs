//! The headings over the character list: a press sorts by that column, a second one turns it.
use super::*;
use crate::bevy_shell::ui::sheet;

/// The columns as the row shows them, with the saved column number and their share of the row.
const COLUMNS: [(u8, &str, f32); 5] = [
    (0, "Postać", 20.),
    (1, "Stan", 13.),
    (4, "Profesja", 26.),
    (3, "Poziom", 20.),
    (2, "Świat", 21.),
];

/// Sorts by `column`, or turns the order around when the list is sorted by it already.
pub(super) fn press(owner: &mut HostOwner, column: u8) {
    let mut preferences = owner.settings.preferences.clone();
    let saved = &mut preferences.miscellaneous;
    if saved.character_sort_column == column {
        saved.character_sort_descending = !saved.character_sort_descending;
    } else {
        saved.character_sort_column = column;
        saved.character_sort_descending = false;
    }
    owner.settings.apply(preferences);
}

pub(super) fn header(
    commands: &mut Commands,
    parent: Entity,
    face: &Handle<Font>,
    request: u64,
    (sorted, descending): (u8, bool),
) {
    let header = commands
        .spawn((
            // The padding is the border and padding of a row, and the pin at its end.
            sheet::styled(
                "selection.header",
                Node {
                    width: percent(100.),
                    flex_shrink: 0.,
                    ..default()
                },
            ),
            ChildOf(parent),
        ))
        .id();
    for (column, caption, share) in COLUMNS {
        let active = column == sorted;
        let button = commands
            .spawn((
                bevy::ui_widgets::Button,
                bevy::input_focus::tab_navigation::TabIndex(0),
                sheet::styled(
                    "selection.sort",
                    Node {
                        width: percent(share),
                        height: percent(100.),
                        align_items: AlignItems::Center,
                        overflow: Overflow::clip(),
                        ..default()
                    },
                ),
                ChildOf(header),
            ))
            .id();
        realm_view::feedback(commands, button);
        let role = if active {
            Role::CharacterAccent
        } else {
            Role::SelectionMuted
        };
        realm_view::label(commands, button, face, caption, 11., role);
        if active {
            arrow(commands, button, descending);
        }
        tag_button(commands, button, request, Choice::Sort(column));
    }
}

/// The direction as a small triangle of plain nodes; the entry fonts have no arrow glyph.
fn arrow(commands: &mut Commands, parent: Entity, descending: bool) {
    let arrow = commands
        .spawn((
            Name::new(if descending {
                "selection.sort.descending"
            } else {
                "selection.sort.ascending"
            }),
            sheet::styled_as(
                "selection.sort.arrow",
                Node {
                    flex_direction: FlexDirection::Column,
                    align_items: AlignItems::Center,
                    flex_shrink: 0.,
                    ..default()
                },
            ),
            Pickable::IGNORE,
            ChildOf(parent),
        ))
        .id();
    let widths = if descending {
        [7_f32, 5., 3.]
    } else {
        [3., 5., 7.]
    };
    for width in widths {
        commands.spawn((
            ImageNode::new(Handle::default()),
            Drawn::new(Role::CharacterAccent),
            sheet::styled(
                "selection.sort.arrow.line",
                Node {
                    width: px(width),
                    height: px(1.5),
                    flex_shrink: 0.,
                    ..default()
                },
            ),
            Pickable::IGNORE,
            ChildOf(arrow),
        ));
    }
}
