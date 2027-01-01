//! Section layout is independent of the draft adapters. The same row IDs handle
//! keyboard navigation, validation, reset, Apply and Cancel in both views.
use super::blocks::{EVENTS, Item, blocks};
use super::*;
use crate::bevy_shell::ui::sheet;
use crate::play::ReferencePreferences;

/// A block of one row is 22 pixels high; the rows of a longer one follow every 20 pixels.
const ALONE: f32 = 22.;
const ROW: f32 = 20.;
/// The captions of the basic page stand in a column of their own.
const CAPTIONS: f32 = 155.;
const INNER: f32 = 17.;

struct PageView<'a, 'w, 's> {
    commands: &'a mut Commands<'w, 's>,
    parent: Entity,
    skins: &'a Skins,
    checks: &'a CheckSkins,
    draft: &'a ReferencePreferences,
}

/// The frame of the rows that belong together.
pub(in super::super) fn block(
    commands: &mut Commands,
    parent: Entity,
    skins: &Skins,
    single: bool,
) -> Entity {
    commands
        .spawn((
            source::frame(skins.inset.clone(), [1.; 4]),
            sheet::styled(
                "options.block",
                Node {
                    width: percent(100.),
                    flex_direction: FlexDirection::Column,
                    flex_shrink: 0.,
                    padding: UiRect {
                        left: px(5.),
                        right: px(5.),
                        top: px(if single { 0. } else { 3. }),
                        bottom: px(if single { 0. } else { 2. }),
                    },
                    ..default()
                },
            ),
            ChildOf(parent),
        ))
        .id()
}

impl PageView<'_, '_, '_> {
    /// A framed part of the basic page under its title; the rows go into it from now on.
    fn section(&mut self, page: Entity, caption: &'static str) {
        let section = self
            .commands
            .spawn((
                source::frame(self.skins.inset.clone(), [1.; 4]),
                sheet::styled(
                    "options.section",
                    Node {
                        width: percent(100.),
                        flex_direction: FlexDirection::Column,
                        flex_shrink: 0.,
                        ..default()
                    },
                ),
                ChildOf(page),
            ))
            .id();
        let bar = self
            .commands
            .spawn((
                sheet::styled(
                    "options.section.title",
                    Node {
                        justify_content: JustifyContent::Center,
                        align_items: AlignItems::Center,
                        flex_shrink: 0.,
                        ..default()
                    },
                ),
                BackgroundColor(Color::srgba(0., 0., 0., 0.22)),
                ChildOf(section),
            ))
            .id();
        self.commands.spawn((
            source::text(
                localized(caption),
                source::font(self.skins.font.clone(), false),
            ),
            ChildOf(bar),
        ));
        self.parent = section;
    }
    /// One row, `indent` pixels further in, with this least height.
    fn row(&mut self, parent: Entity, row: &Row, height: f32, indent: f32, look: rows::Look) {
        let entity = spawn_row(
            self.commands,
            self.skins,
            self.checks,
            row,
            self.draft,
            rows::Look { height, ..look },
        );
        let place = self
            .commands
            .spawn((
                sheet::styled(
                    "options.row.place",
                    Node {
                        width: percent(100.),
                        flex_shrink: 0.,
                        flex_direction: FlexDirection::Column,
                        padding: UiRect::left(px(indent)),
                        ..default()
                    },
                ),
                ChildOf(parent),
            ))
            .id();
        self.commands.entity(place).add_child(entity);
    }
    /// A row that stands alone: a list without a frame, any other row in its own.
    fn field(&mut self, row: &Row, look: rows::Look) {
        if matches!(row.editor, Editor::Choice { .. }) {
            self.row(self.parent, row, ROW, 0., look);
        } else {
            let block = block(self.commands, self.parent, self.skins, true);
            self.row(block, row, ALONE, 0., look);
        }
    }
    fn block(&mut self, page: Page, items: &[Item], look: rows::Look) {
        if let [Item::Row(id)] = items {
            if let Some(row) = metadata::find(page, id) {
                self.field(&row, look);
            }
            return;
        }
        let block = block(self.commands, self.parent, self.skins, false);
        for item in items {
            match *item {
                Item::Row(id) | Item::Inner(id) => {
                    let indent = if matches!(item, Item::Inner(_)) {
                        INNER
                    } else {
                        0.
                    };
                    if let Some(row) = metadata::find(page, id) {
                        self.row(block, &row, ROW, indent, look);
                    }
                }
                Item::Caption(caption) => {
                    section::label(self.commands, block, self.skins, localized(caption));
                }
                Item::FrameRate => {
                    self.commands.spawn((
                        GraphicsStatus,
                        source::text("Bevy", source::font(self.skins.font.clone(), false)),
                        sheet::styled(
                            "graphics.current",
                            Node {
                                min_height: px(ROW),
                                margin: UiRect::left(px(INNER)),
                                flex_shrink: 0.,
                                ..default()
                            },
                        ),
                        ChildOf(block),
                    ));
                }
            }
        }
    }
    /// A caption and check boxes beside it, each with its name and the original's width.
    fn strip(
        &mut self,
        parent: Entity,
        (caption, column): (&'static str, f32),
        fields: &[Row],
        names: &[(&'static str, f32)],
    ) {
        let line = self
            .commands
            .spawn((
                sheet::styled(
                    "options.strip",
                    Node {
                        width: percent(100.),
                        flex_shrink: 0.,
                        min_height: px(ROW),
                        align_items: AlignItems::Center,
                        ..default()
                    },
                ),
                ChildOf(parent),
            ))
            .id();
        self.commands.spawn((
            source::text(
                format!("{}:", localized(caption)),
                source::font(self.skins.font.clone(), false),
            ),
            sheet::styled(
                "options.strip.caption",
                Node {
                    width: px(column),
                    flex_shrink: 0.,
                    ..default()
                },
            ),
            ChildOf(line),
        ));
        for (row, &(name, width)) in fields.iter().zip(names) {
            let original = name;
            let name = localized(name);
            let item = checkbox(
                self.commands,
                self.skins,
                self.checks,
                (name, row.id),
                Control::Check(row.id),
                false,
                row.value(self.draft) == Value::Check(true),
            );
            let mut node = source::checkbox_row(false);
            // A longer translation takes the place that it needs, and a gap before the next box.
            node.width = px(if name == original {
                width
            } else {
                width.max(24. + 7. * name.chars().count() as f32)
            });
            self.commands.entity(item).try_insert(node);
            if !row.enabled(self.draft) {
                self.commands
                    .entity(item)
                    .try_insert(bevy::ui::InteractionDisabled);
            }
            self.commands.entity(line).add_child(item);
        }
    }
    fn bars(&mut self, fields: &[Row]) {
        let block = block(self.commands, self.parent, self.skins, false);
        for (label, rows) in [
            "Bottom Action Bars",
            "Left Action Bars",
            "Right Action Bars",
        ]
        .into_iter()
        .zip(fields.as_chunks::<4>().0)
        {
            self.strip(
                block,
                (label, CAPTIONS),
                rows,
                &[("All", 41.), ("Bar 1", 55.), ("Bar 2", 55.), ("Bar 3", 55.)],
            );
        }
    }
    /// The switch of the automatic screenshots over its events in two columns.
    fn events(&mut self) {
        let block = block(self.commands, self.parent, self.skins, false);
        if let Some(row) = metadata::find(Page::Screenshots, "screenshots.automatic") {
            self.row(block, &row, ROW, 0., rows::Look::default());
        }
        let pair = self
            .commands
            .spawn((
                sheet::styled(
                    "options.events",
                    Node {
                        width: percent(100.),
                        flex_shrink: 0.,
                        padding: UiRect::left(px(INNER)),
                        ..default()
                    },
                ),
                ChildOf(block),
            ))
            .id();
        for ids in EVENTS {
            let column = self
                .commands
                .spawn((
                    sheet::styled(
                        "options.events.column",
                        Node {
                            width: percent(50.),
                            flex_direction: FlexDirection::Column,
                            ..default()
                        },
                    ),
                    ChildOf(pair),
                ))
                .id();
            for id in ids {
                let Some(mut row) = metadata::find(Page::Screenshots, id) else {
                    continue;
                };
                row.label = localized(row.label)
                    .strip_prefix("Capture on ")
                    .unwrap_or(localized(row.label));
                self.row(column, &row, ROW, 0., rows::Look::default());
            }
        }
    }
    fn basic(&mut self, fields: &[Row]) {
        let page = self.parent;
        let look = rows::Look {
            caption: px(CAPTIONS - 5.),
            ..default()
        };
        self.section(page, "Gameplay");
        for row in &fields[..4] {
            self.field(row, look);
        }
        self.section(page, "Interface");
        self.strip(
            self.parent,
            ("HUD Style", CAPTIONS),
            &fields[4..6],
            &[("Show Bars", 84.), ("Show Arcs", 84.)],
        );
        self.bars(&fields[6..18]);
        self.field(&fields[18], look);
        self.section(page, "Graphics");
        self.field(&fields[19], look);
        self.field(&fields[20], look);
        self.section(page, "Sound");
        self.field(&fields[21], look);
    }
}

pub(super) fn build(
    commands: &mut Commands,
    parent: Entity,
    skins: &Skins,
    checks: &CheckSkins,
    draft: &ReferencePreferences,
    page: Page,
) {
    let mut view = PageView {
        commands,
        parent,
        skins,
        checks,
        draft,
    };
    let fields = metadata::rows(page);
    let look = rows::Look {
        // The two lists of the graphics page are wider than those of the others.
        choice: if page == Page::Graphics { 200. } else { 150. },
        ..default()
    };
    match page {
        Page::Basic => return view.basic(fields),
        Page::Screenshots => {
            for id in ["screenshots.game-only", "screenshots.backlog"] {
                if let Some(row) = metadata::find(page, id) {
                    view.field(&row, look);
                }
            }
            return view.events();
        }
        Page::ActionBars => {
            if let Some(first) = fields
                .iter()
                .position(|row| row.id == "action_bars.bottom_all")
            {
                view.bars(&fields[first..]);
            }
        }
        _ => {}
    }
    let mut shown = Vec::new();
    for items in blocks(page) {
        view.block(page, items, look);
        shown.extend(items.iter().filter_map(|item| match item {
            Item::Row(id) | Item::Inner(id) => Some(*id),
            _ => None,
        }));
    }
    if page == Page::ActionBars {
        super::super::bar_clear::build(view.commands, parent, skins);
    }
    for row in fields {
        let strip = ["bottom", "left", "right"].iter().any(|side| {
            row.id
                .strip_prefix("action_bars.")
                .and_then(|id| id.strip_prefix(*side))
                .is_some_and(|id| matches!(id, "_all" | "_1" | "_2" | "_3"))
        });
        if !strip && !shown.contains(&row.id) {
            view.field(row, look);
        }
    }
}
