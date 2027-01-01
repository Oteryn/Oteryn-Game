//! The two lists of the window: a heading, rows of columns and the scroll bar.
use super::*;
use crate::bevy_shell::game_ui::parts;
use crate::bevy_shell::ui::sheet;

/// A column's heading and width; the last column takes the rest.
pub(super) type Column = (fn() -> &'static str, f32);

pub(super) const TEAMS: [Column; 5] = [
    (|| tr!("Activity"), 212.),
    (|| tr!("Level"), 80.),
    (|| tr!("Team size"), 105.),
    (|| tr!("Leader"), 145.),
    (|| tr!("Status"), 0.),
];
pub(super) const APPLICANTS: [Column; 4] = [
    (|| tr!("Name"), 110.),
    (|| tr!("Level"), 45.),
    (|| tr!("Vocation"), 75.),
    (|| tr!("Status"), 0.),
];
const EDGE: Color = Color::srgb_u8(117, 117, 117);
/// Even, odd and selected rows, as in the other lists.
const ROWS: [Color; 2] = [Color::srgb_u8(72, 72, 72), Color::srgb_u8(65, 65, 65)];
const SELECTED: Color = Color::srgb_u8(88, 88, 88);

pub(super) struct Row {
    pub button: Button,
    cells: Vec<Entity>,
}

fn cell(commands: &mut Commands, parent: Entity, columns: &[Column], index: usize) -> Entity {
    let last = index + 1 == columns.len();
    let width = columns.get(index).map_or(0., |column| column.1);
    commands
        .spawn((
            sheet::styled(
                "team_finder.cell",
                Node {
                    width: if last { auto() } else { px(width) },
                    flex_grow: if last { 1. } else { 0. },
                    flex_basis: if last { px(0.) } else { auto() },
                    flex_shrink: 0.,
                    min_width: px(0.),
                    border: UiRect::left(px(if index == 0 { 0. } else { 1. })),
                    ..default()
                },
            ),
            BorderColor::all(Color::NONE),
            Pickable::IGNORE,
            ChildOf(parent),
        ))
        .id()
}

pub(super) fn row(commands: &mut Commands, skins: &Skins, list: Entity, columns: &[Column]) -> Row {
    let entity = commands
        .spawn((
            bevy::ui_widgets::Button,
            bevy::picking::hover::Hovered::default(),
            TabIndex(0),
            sheet::styled(
                "team_finder.table.row",
                Node {
                    width: percent(100.),
                    flex_shrink: 0.,
                    align_items: AlignItems::Center,
                    ..default()
                },
            ),
            BackgroundColor(Color::NONE),
            ChildOf(list),
        ))
        .observe(activate)
        .id();
    let cells: Vec<_> = (0..columns.len())
        .map(|index| {
            let cell = cell(commands, entity, columns, index);
            label(commands, skins, cell, "")
        })
        .collect();
    let text = cells.first().copied().unwrap_or(entity);
    Row {
        button: Button { entity, text },
        cells,
    }
}

impl Row {
    pub(super) fn show(
        &self,
        commands: &mut Commands,
        index: usize,
        selected: bool,
        values: &[String],
    ) {
        let ground = if selected { SELECTED } else { ROWS[index % 2] };
        commands
            .entity(self.button.entity)
            .try_insert(BackgroundColor(ground));
        for (place, cell) in self.cells.iter().enumerate() {
            let value = values.get(place).cloned().unwrap_or_default();
            commands.entity(*cell).try_insert(Text::new(value));
        }
    }
}

/// The list takes the height that the other parts of its page leave.
pub(super) fn result_list(
    commands: &mut Commands,
    skins: &Skins,
    page: Entity,
    name: &'static str,
    columns: &[Column],
) -> (Entity, Entity) {
    let frame = commands
        .spawn((
            sheet::styled(
                name,
                Node {
                    flex_grow: 1.,
                    flex_basis: px(0.),
                    min_height: px(0.),
                    ..default()
                },
            ),
            sheet::background(name),
            BorderColor {
                top: Color::srgb_u8(20, 20, 20),
                left: Color::srgb_u8(20, 20, 20),
                bottom: EDGE,
                right: EDGE,
            },
            ChildOf(page),
        ))
        .id();
    let table = commands
        .spawn((
            sheet::styled(
                "team_finder.table",
                Node {
                    flex_grow: 1.,
                    flex_basis: px(0.),
                    min_width: px(0.),
                    min_height: px(0.),
                    flex_direction: FlexDirection::Column,
                    ..default()
                },
            ),
            ChildOf(frame),
        ))
        .id();
    let heading = commands
        .spawn((
            sheet::styled(
                "team_finder.table.heading",
                Node {
                    width: percent(100.),
                    flex_shrink: 0.,
                    ..default()
                },
            ),
            sheet::background("team_finder.table.heading"),
            ChildOf(table),
        ))
        .id();
    for (index, (title, _)) in columns.iter().enumerate() {
        let cell = cell(commands, heading, columns, index);
        commands.entity(cell).try_insert(BorderColor::all(EDGE));
        caption(commands, skins, cell, *title);
    }
    let list = commands
        .spawn((
            ScrollArea,
            sheet::styled(
                "team_finder.table.rows",
                Node {
                    flex_grow: 1.,
                    flex_basis: px(0.),
                    min_height: px(0.),
                    overflow: Overflow::scroll_y(),
                    flex_direction: FlexDirection::Column,
                    ..default()
                },
            ),
            ChildOf(table),
        ))
        .id();
    parts::scrollbar(commands, frame, list);
    // The message of an empty list stands in its middle.
    let status = label(commands, skins, list, "");
    commands.entity(status).try_insert((
        TextLayout::justify(Justify::Center),
        sheet::styled(
            "team_finder.table.status",
            Node {
                margin: auto().all(),
                ..default()
            },
        ),
    ));
    (list, status)
}
