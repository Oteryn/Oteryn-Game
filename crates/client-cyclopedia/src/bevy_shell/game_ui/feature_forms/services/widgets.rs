//! The pieces of the native bodies, in the look of the parts of the large windows.
use super::*;
use crate::bevy_shell::ui::sheet;

/// The number of a list or selector in the window's content.
#[derive(Component, Clone, Copy, Debug)]
pub struct Slot(pub usize);
/// The number of a text in the window's content.
#[derive(Component, Clone, Copy, Debug)]
pub struct Line(pub usize);
/// Where the portrait of the chosen character goes.
#[derive(Component, Clone, Copy, Debug)]
pub struct Portrait;
/// The widths of a list's columns, where 0 takes the rest of the row, and the edge of its
/// pictures.
#[derive(Component, Clone, Copy, Debug)]
pub(super) struct Columns(pub &'static [f32], pub f32);

/// The height of a list row.
const ROW: f32 = 18.;
/// The height of a row with a large picture.
const CARD: f32 = 52.;
const GAP: f32 = 5.;
/// The height of one line of text.
const STATUS: f32 = 14.;

/// The window under construction.
pub struct Body<'a, 'w, 's> {
    pub commands: &'a mut Commands<'w, 's>,
    pub skin: &'a Skins,
    pub root: Entity,
    pub panel: Entity,
    pub generation: u64,
    pub layout: &'a Layout,
    pub pending: bool,
}

impl Body<'_, '_, '_> {
    /// The window's own width; its height follows the content.
    pub fn width(&mut self, width: f32) {
        self.commands
            .entity(self.panel)
            .entry::<Node>()
            .and_modify(move |mut node| node.width = px(width));
    }

    pub fn tabs(&mut self, kind: Kind) {
        let tabs = kind.tabs();
        let entries: Vec<(Picture, &str)> =
            tabs.iter().map(|tab| (Picture::None, tr(tab.1))).collect();
        let bar = parts::tabs(
            self.commands,
            self.skin,
            self.panel,
            &entries,
            TabsSpec {
                selected: tabs.iter().position(|tab| tab.0 == kind).unwrap_or(0),
                width: 140.,
                height: 20.,
                icon: 0.,
            },
        );
        self.commands.entity(bar).observe(switched);
    }

    fn node(&mut self, parent: Entity, node: impl Bundle) -> Entity {
        self.commands.spawn((node, ChildOf(parent))).id()
    }

    /// Children beside each other; what does not fit goes to a further line.
    pub fn row(&mut self, parent: Entity) -> Entity {
        self.node(
            parent,
            sheet::styled(
                "service.row",
                Node {
                    width: percent(100.),
                    flex_shrink: 0.,
                    flex_wrap: FlexWrap::Wrap,
                    align_items: AlignItems::Center,
                    column_gap: px(GAP),
                    row_gap: px(GAP),
                    ..default()
                },
            ),
        )
    }

    /// Columns of a window, one for each share of its width.
    pub fn columns<const N: usize>(&mut self, shares: [f32; N]) -> [Entity; N] {
        let row = self.node(
            self.panel,
            sheet::styled(
                "service.columns",
                Node {
                    width: percent(100.),
                    flex_shrink: 0.,
                    ..default()
                },
            ),
        );
        shares.map(|share| {
            self.node(
                row,
                sheet::styled(
                    "service.column",
                    Node {
                        flex_grow: share,
                        flex_basis: px(0.),
                        min_width: px(0.),
                        flex_direction: FlexDirection::Column,
                        row_gap: px(GAP),
                        ..default()
                    },
                ),
            )
        })
    }

    fn text(&mut self, parent: Entity, value: &str) -> Entity {
        let text = self
            .commands
            .spawn((
                source::text(value, source::font(self.skin.font.clone(), false)),
                ChildOf(parent),
            ))
            .id();
        self.commands.entity(text).try_insert((
            TextLayout::default(),
            sheet::styled(
                "service.text",
                Node {
                    max_width: percent(100.),
                    flex_shrink: 0.,
                    ..default()
                },
            ),
        ));
        text
    }

    pub fn label(&mut self, parent: Entity, value: &'static str) {
        self.text(parent, tr(value));
    }

    /// A text field after the form's own label for it.
    pub fn labelled(&mut self, parent: Entity, index: usize, width: f32) {
        if let Some(label) = self.layout.labels.get(index).copied() {
            self.label(parent, label);
            self.field(parent, index, px(width));
        }
    }

    /// A text the session changes.
    pub fn line(&mut self, parent: Entity, line: usize) {
        let text = self.text(parent, "");
        self.commands.entity(text).try_insert(Line(line));
    }

    /// The answer of the server. Its row stays while it is empty, so that a question on its way
    /// and its answer do not resize the window.
    pub fn status(&mut self, parent: Entity, line: usize) {
        let text = self.text(parent, "");
        self.commands
            .entity(text)
            .try_insert(Line(line))
            .entry::<Node>()
            .and_modify(|mut node| node.min_height = px(STATUS));
    }

    /// A session text that scrolls inside this height.
    pub fn log(&mut self, parent: Entity, line: usize, height: f32) {
        let frame = self
            .commands
            .spawn((
                sheet::styled(
                    "service.log",
                    Node {
                        width: percent(100.),
                        height: px(height),
                        flex_shrink: 0.,
                        ..default()
                    },
                ),
                source::frame(self.skin.inset.clone(), [1.; 4]),
                ChildOf(parent),
            ))
            .id();
        let area = self
            .commands
            .spawn((
                ScrollArea,
                sheet::styled(
                    "service.log.scroll",
                    Node {
                        flex_grow: 1.,
                        flex_basis: px(0.),
                        min_width: px(0.),
                        height: percent(100.),
                        overflow: Overflow::scroll_y(),
                        flex_direction: FlexDirection::Column,
                        ..default()
                    },
                ),
                ChildOf(frame),
            ))
            .id();
        self.line(area, line);
        parts::scrollbar(self.commands, frame, area);
    }

    /// A list with these columns; the player chooses one row of it.
    pub fn list(&mut self, parent: Entity, slot: usize, columns: &'static [f32], height: f32) {
        self.cells(parent, slot, (columns, 16.), Cells::Rows(ROW), height);
    }

    /// A list of tiles of this size, each with the colour or the short text of its row.
    pub fn tiles(&mut self, parent: Entity, slot: usize, size: Vec2, height: f32) {
        self.cells(parent, slot, (&[0.], 16.), Cells::Tiles(size), height);
    }

    /// A list of this many high rows with one text, each with a large picture.
    pub fn cards(&mut self, parent: Entity, slot: usize, count: f32) {
        self.cells(parent, slot, (&[0.], 48.), Cells::Rows(CARD), CARD * count);
    }

    fn cells(
        &mut self,
        parent: Entity,
        slot: usize,
        (columns, picture): (&'static [f32], f32),
        cells: Cells,
        height: f32,
    ) {
        let holder = self.node(
            parent,
            sheet::styled(
                "service.list",
                Node {
                    width: percent(100.),
                    height: px(height),
                    flex_shrink: 0.,
                    flex_direction: FlexDirection::Column,
                    ..default()
                },
            ),
        );
        let list = parts::list(
            self.commands,
            holder,
            ListSpec {
                cells,
                count: 0,
                selected: None,
                remember: u32::try_from(slot)
                    .ok()
                    .map(|slot| (self.layout.title, slot)),
            },
        );
        self.commands
            .entity(list)
            .try_insert((Slot(slot), Columns(columns, picture)))
            .observe(picked)
            .observe(fill);
    }

    /// A selector with the rows of this number.
    pub fn choice(&mut self, parent: Entity, slot: usize, width: f32) {
        let combo = parts::combo(self.commands, self.skin, parent, Vec::new(), 0, width);
        self.commands
            .entity(combo)
            .try_insert(Slot(slot))
            .observe(picked);
    }

    /// The text field of this number, with what the session holds in it.
    pub fn field(&mut self, parent: Entity, index: usize, width: Val) {
        let mut editor =
            EditableText::new(self.layout.fields.get(index).map_or("", String::as_str));
        editor.max_characters = Some(8192);
        editor.visible_lines = Some(1.);
        self.commands.spawn((
            Field(index),
            TextInput,
            editor,
            TabIndex(0),
            source::font(self.skin.font.clone(), false),
            TextColor(source::TEXT_COLOR),
            TextLayout::no_wrap(),
            TextCursorStyle::default(),
            sheet::styled(
                "service.field",
                Node {
                    width,
                    flex_shrink: 0.,
                    ..default()
                },
            ),
            source::frame(self.skin.inset.clone(), [1.; 4]),
            ChildOf(parent),
        ));
    }

    /// The form's button of this number; it grows with a longer translation.
    pub fn button(&mut self, parent: Entity, action: usize) {
        if let Some(caption) = self.layout.buttons.get(action).copied() {
            self.control(parent, Some(action), tr(caption));
        }
    }

    pub fn buttons(&mut self, parent: Entity, actions: &[usize]) {
        for action in actions {
            self.button(parent, *action);
        }
    }

    fn control(&mut self, parent: Entity, action: Option<usize>, caption: &str) {
        let button = self
            .commands
            .spawn((
                source::button_width(self.skin.buttons.clone(), Val::Auto),
                Control {
                    generation: self.generation,
                    root: self.root,
                    action,
                },
                ChildOf(parent),
            ))
            .observe(activate)
            .id();
        self.commands
            .entity(button)
            .entry::<Node>()
            .and_modify(|mut node| {
                node.min_width = px(58.);
                node.padding = px(8.).horizontal();
            });
        if self.pending && action.is_some() {
            self.commands.entity(button).try_insert(InteractionDisabled);
        }
        self.commands.spawn((
            source::button_caption(caption, self.skin.font.clone()),
            ChildOf(button),
        ));
    }

    /// The sunken place of the portrait.
    pub fn portrait(&mut self, parent: Entity) {
        self.commands.spawn((
            Portrait,
            sheet::styled(
                "service.portrait",
                Node {
                    flex_shrink: 0.,
                    align_items: AlignItems::Center,
                    justify_content: JustifyContent::Center,
                    overflow: Overflow::clip(),
                    ..default()
                },
            ),
            source::frame(self.skin.inset.clone(), [1.; 4]),
            ChildOf(parent),
        ));
    }

    /// The groove between two parts of the window.
    pub fn rule(&mut self) {
        self.commands.spawn((
            sheet::styled(
                "service.groove",
                Node {
                    width: percent(100.),
                    flex_shrink: 0.,
                    ..default()
                },
            ),
            sheet::background("service.groove"),
            crate::bevy_shell::local_art::skin::Dress::Groove,
            ChildOf(self.panel),
        ));
    }

    /// The groove and the buttons of the whole window at its lower right, Close as the last.
    pub fn footer(&mut self, actions: &[usize]) {
        self.rule();
        let row = self.row(self.panel);
        self.commands
            .entity(row)
            .entry::<Node>()
            .and_modify(|mut node| node.justify_content = JustifyContent::End);
        self.buttons(row, actions);
        self.control(row, None, tr!("Close"));
    }
}

/// One column of a row, cut at its width.
pub fn cell(commands: &mut Commands, skins: &Skins, parent: Entity, text: &str, width: f32) {
    let rest = width == 0.;
    let column = commands
        .spawn((
            sheet::styled(
                "service.cell",
                Node {
                    width: if rest { Val::Auto } else { px(width) },
                    flex_grow: if rest { 1. } else { 0. },
                    flex_basis: if rest { px(0.) } else { Val::Auto },
                    flex_shrink: if rest { 1. } else { 0. },
                    min_width: px(0.),
                    overflow: Overflow::clip(),
                    ..default()
                },
            ),
            Pickable::IGNORE,
            ChildOf(parent),
        ))
        .id();
    if !text.is_empty() {
        commands.spawn((
            source::text(text, source::font(skins.font.clone(), false)),
            ChildOf(column),
        ));
    }
}
