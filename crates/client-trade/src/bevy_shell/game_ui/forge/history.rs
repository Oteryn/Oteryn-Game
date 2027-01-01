//! The tab History: the attempts and conversions the server keeps, nine to a page.
use super::{
    shell::{GOOD, SHORT, button, group, label},
    wording::{action, details},
    *,
};
use crate::bevy_shell::ui::sheet;
use oteryn_client_ui_bevy as source;

const ROWS: usize = 9;
const HEAD: f32 = 16.;
/// The table with its frame, above the row of page buttons.
const TABLE: f32 = 288.;
const ROW: f32 = 30.;
/// The line between two captions.
const SHADE: Color = Color::srgb_u8(112, 112, 112);
/// The server sends no date, so OTClient's first column is left out.
const COLUMNS: [(&str, f32); 3] = [("Action", 110.), ("Result", 70.), ("Details", 286.)];

pub(super) fn last_page(rows: &[(u64, Receipt)]) -> usize {
    rows.len().saturating_sub(1) / ROWS
}

#[derive(PartialEq)]
struct Table {
    /// `None` until the server has answered.
    rows: Option<Vec<Receipt>>,
    page: usize,
    last: usize,
}
pub(super) struct View {
    table: Region<Table>,
}

pub(super) fn build(page: Entity) -> View {
    View {
        table: Region::new(page),
    }
}

fn cell(commands: &mut Commands, parent: Entity, width: f32) -> Entity {
    group(
        commands,
        parent,
        sheet::styled(
            "forge.history.cell",
            Node {
                width: px(width),
                height: percent(100.),
                flex_shrink: 0.,
                align_items: AlignItems::Center,
                overflow: Overflow::clip(),
                ..default()
            },
        ),
    )
}

impl View {
    pub fn show(&mut self, commands: &mut Commands, draw: &Draw) {
        let (skins, state) = (draw.skins, draw.state);
        let page = state.history_page;
        let next = Table {
            rows: state.history.as_ref().map(|rows| {
                rows.iter()
                    .skip(page * ROWS)
                    .take(ROWS)
                    .map(|(_, receipt)| receipt.clone())
                    .collect()
            }),
            page,
            last: last_page(state.history.as_deref().unwrap_or_default()),
        };
        let holder = self.table.entity;
        self.table.show(commands, next, |commands, shown| {
            let table = commands
                .spawn((
                    source::frame(skins.inset.clone(), [1.; 4]),
                    sheet::styled(
                        "forge.history",
                        Node {
                            width: percent(100.),
                            height: px(TABLE),
                            flex_shrink: 0.,
                            flex_direction: FlexDirection::Column,
                            ..default()
                        },
                    ),
                    ChildOf(holder),
                ))
                .id();
            let line = |commands: &mut Commands, height: f32, color: Color| {
                let line = group(
                    commands,
                    table,
                    sheet::styled(
                        "forge.history.line",
                        Node {
                            width: percent(100.),
                            height: px(height),
                            flex_shrink: 0.,
                            ..default()
                        },
                    ),
                );
                commands.entity(line).try_insert(BackgroundColor(color));
                line
            };
            let head = line(commands, HEAD, Color::srgb_u8(54, 54, 54));
            for (index, (name, width)) in COLUMNS.into_iter().enumerate() {
                let field = cell(commands, head, width);
                if index > 0 {
                    commands
                        .entity(field)
                        .try_insert((Name::new("forge.column"), BorderColor::all(SHADE)))
                        .entry::<Node>()
                        .and_modify(|mut node| node.border.left = px(1.));
                }
                label(
                    commands,
                    skins,
                    field,
                    oteryn_client_ui::localization::tr(name),
                    None,
                );
            }
            match &shown.rows {
                None => {
                    label(commands, skins, table, tr!("Waiting for the server…"), None);
                }
                Some(rows) if rows.is_empty() => {
                    label(
                        commands,
                        skins,
                        table,
                        tr!("You have not used the forge yet."),
                        None,
                    );
                }
                Some(rows) => {
                    for (index, receipt) in rows.iter().enumerate() {
                        let color = if index % 2 == 0 {
                            Color::srgb_u8(72, 72, 72)
                        } else {
                            Color::srgb_u8(65, 65, 65)
                        };
                        let row = line(commands, ROW, color);
                        let good = receipt.applied && receipt.succeeded;
                        let (word, color) = if good {
                            (tr!("Successful"), GOOD)
                        } else {
                            (tr!("Failed"), SHORT)
                        };
                        for ((_, width), (text, color)) in COLUMNS.into_iter().zip([
                            (action(receipt.operation).to_owned(), None),
                            (word.to_owned(), Some(color)),
                            (details(receipt), None),
                        ]) {
                            let field = cell(commands, row, width);
                            label(commands, skins, field, text, color);
                        }
                    }
                }
            }
            let bar = group(
                commands,
                holder,
                sheet::styled(
                    "forge.history.pages",
                    Node {
                        width: percent(100.),
                        flex_shrink: 0.,
                        justify_content: JustifyContent::SpaceBetween,
                        align_items: AlignItems::Center,
                        ..default()
                    },
                ),
            );
            let side = |commands: &mut Commands| {
                group(
                    commands,
                    bar,
                    sheet::styled("forge.history.side", Node::default()),
                )
            };
            let left = side(commands);
            if shown.page > 0 {
                let kind = Kind::HistoryPage(shown.page - 1);
                button(
                    commands,
                    skins,
                    left,
                    kind,
                    tr!("Previous Page"),
                    100.,
                    true,
                );
            }
            // A single page is not numbered.
            if shown.last > 0 {
                let text = format!("{}/{}", shown.page + 1, shown.last + 1);
                label(commands, skins, bar, text, None);
            }
            let right = side(commands);
            if shown.page < shown.last {
                let kind = Kind::HistoryPage(shown.page + 1);
                button(commands, skins, right, kind, tr!("Next Page"), 100., true);
            }
        });
    }
}
