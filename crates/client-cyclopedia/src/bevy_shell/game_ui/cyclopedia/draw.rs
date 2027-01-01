//! Small pieces shared by the pages of the Character tab.
use super::Skins;
use crate::bevy_shell::ui::sheet;
use bevy::{prelude::*, text::LineBreak};
use oteryn_client_ui_bevy as source;

pub(super) fn grey(value: u8) -> Color {
    Color::srgb_u8(value, value, value)
}
/// Every other line of a table is lighter.
pub(super) fn shade(index: usize) -> Color {
    grey(if index.is_multiple_of(2) { 72 } else { 65 })
}
/// The ink of a label beside its value, and of the value.
pub(super) fn label_ink() -> Color {
    grey(146)
}
pub(super) fn value_ink() -> Color {
    grey(192)
}

pub(super) struct Draw<'a, 'w, 's> {
    pub commands: &'a mut Commands<'w, 's>,
    pub skins: &'a Skins,
}
impl Draw<'_, '_, '_> {
    pub fn node(&mut self, parent: Entity, node: impl Bundle) -> Entity {
        self.commands.spawn((node, ChildOf(parent))).id()
    }
    pub fn column(&mut self, parent: Entity, width: Val) -> Entity {
        self.node(
            parent,
            sheet::layout(
                "cyclopedia.column",
                Node {
                    width,
                    flex_shrink: 0.,
                    flex_direction: FlexDirection::Column,
                    ..default()
                },
            ),
        )
    }
    pub fn text(&mut self, parent: Entity, value: impl Into<String>, ink: Color) -> Entity {
        self.commands
            .spawn((
                source::text(value, source::font(self.skins.font.clone(), false)),
                ChildOf(parent),
            ))
            .try_insert(TextColor(ink))
            .id()
    }
    /// A label at the left and its value at the right end of one line.
    pub fn pair(
        &mut self,
        parent: Entity,
        label: impl Into<String>,
        value: impl Into<String>,
        ink: Color,
    ) -> Entity {
        let row = self.node(
            parent,
            sheet::styled(
                "cyclopedia.pair",
                Node {
                    width: percent(100.),
                    flex_shrink: 0.,
                    justify_content: JustifyContent::SpaceBetween,
                    align_items: AlignItems::Center,
                    ..default()
                },
            ),
        );
        self.text(row, label, label_ink());
        self.text(row, value, ink);
        row
    }
    /// The 5 px bar of a line of the statistics.
    pub fn bar(&mut self, parent: Entity, part: (u64, u64), color: Color) -> Entity {
        let bar = crate::bevy_shell::game_ui::parts::progress(
            self.commands,
            self.skins,
            parent,
            part,
            "",
            color,
        );
        self.commands
            .entity(bar)
            .entry::<Node>()
            .and_modify(|mut node| node.height = px(5.));
        bar
    }
    /// A line of a table: every other one is lighter.
    pub fn table_row(&mut self, parent: Entity, index: usize, height: Val) -> Entity {
        let row = self.node(
            parent,
            sheet::styled(
                "cyclopedia.table.row",
                Node {
                    width: percent(100.),
                    min_height: height,
                    flex_shrink: 0.,
                    align_items: AlignItems::Center,
                    ..default()
                },
            ),
        );
        self.commands
            .entity(row)
            .try_insert(BackgroundColor(shade(index)));
        row
    }
    /// Text in a cell of the given width; the text wraps inside it.
    pub fn cell(&mut self, row: Entity, value: impl Into<String>, width: Val, ink: Color) {
        let text = self.text(row, value, ink);
        self.commands
            .entity(text)
            .try_insert(TextLayout::linebreak(LineBreak::WordOrCharacter))
            .entry::<Node>()
            .and_modify(move |mut node| {
                node.width = width;
                node.min_width = px(0.);
                if width == Val::Auto {
                    node.flex_grow = 1.;
                    node.flex_basis = px(0.);
                } else {
                    node.flex_shrink = 0.;
                }
            });
    }
}
