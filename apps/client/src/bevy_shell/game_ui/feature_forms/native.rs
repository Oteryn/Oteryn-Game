//! Window bodies with their own layout for forms that were text and number fields before.
//! The form keeps its data, buttons and requests. A body places the same `Control`s, shows the
//! session's values as lists, marks and pictures, and turns a picked row into the form's value.
use super::super::parts::{self, Cells, FillCell, HoverText, List, ListSpec, Picture};
use super::*;
use crate::bevy_shell::local_art::{controls::RadioMark, skin::Dress};
use crate::play::PlayLink;
use bevy::{
    ui::Checked,
    ui_widgets::{Button, ValueChange},
};
use std::collections::BTreeMap;

mod exiva;

/// The forms that have a body of their own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Exiva,
}

impl Kind {
    pub(super) fn of(title: &str) -> Option<Self> {
        [(tr!("Exiva permissions"), Self::Exiva)]
            .into_iter()
            .find_map(|(known, kind)| (known == title).then_some(kind))
    }

    pub(super) fn width(self) -> f32 {
        match self {
            Self::Exiva => exiva::WIDTH,
        }
    }

    /// The form's buttons at the right end of the window's last line, before Close.
    fn footer(self) -> &'static [usize] {
        match self {
            Self::Exiva => exiva::FOOTER,
        }
    }

    fn model(self, link: &PlayLink) -> Model {
        match self {
            Self::Exiva => exiva::model(&link.exiva_panel()),
        }
    }

    fn build(self, body: &mut Body, page: Entity) {
        match self {
            Self::Exiva => exiva::build(body, page),
        }
    }
}

/// The space between the window's edge and its content, below the caption.
pub(super) const PADDING: UiRect = UiRect {
    left: Val::Px(16.),
    right: Val::Px(16.),
    top: Val::Px(33.),
    bottom: Val::Px(16.),
};

/// English and Polish side by side; the other languages come from the shared catalogue.
pub(super) fn local(en: &'static str, pl: &'static str) -> &'static str {
    use oteryn_client_ui::localization::{Language, current, tr};
    if current() == Language::Pl {
        pl
    } else {
        tr(en)
    }
}

/// A row of a list. `key` finds the picked row again after new data, `value` goes to the form.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Row {
    pub key: String,
    pub value: String,
    pub picture: Option<Picture>,
    pub cells: Vec<String>,
    /// The session's own choice, used until the player picks another row.
    pub chosen: bool,
}

/// Everything a body shows, read from the session each frame.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Model {
    pub status: String,
    pub texts: Vec<String>,
    pub marks: Vec<bool>,
    pub lists: Vec<Vec<Row>>,
}

/// What a list shows and which form value its picked row gives.
#[derive(Component, Clone, Copy)]
pub(super) struct Rows {
    pub list: usize,
    pub field: usize,
    /// The width of each cell; zero takes the rest of the row.
    pub columns: &'static [f32],
    /// The edge of a row's picture.
    pub icon: f32,
}

#[derive(Component)]
pub(super) struct LiveText(usize);
#[derive(Component)]
pub(super) struct LiveMark {
    index: usize,
    row: Entity,
}
/// The second choice of a pair that one form button switches; it acts only while it is off.
#[derive(Component)]
struct Echo {
    action: usize,
    mark: usize,
}

#[derive(Resource, Default)]
pub(super) struct State {
    model: Option<Model>,
    drawn: Option<(Entity, Model)>,
    /// The picked row of each form value: its list and key.
    picks: BTreeMap<usize, (usize, String)>,
}

impl State {
    /// Reads the shown form's values and puts its status in place of the technical text.
    pub(super) fn read(&mut self, link: &PlayLink, view: &mut FormView) {
        self.model = Kind::of(view.title).map(|kind| kind.model(link));
        if let Some(model) = &self.model {
            view.text.clone_from(&model.status);
        }
    }

    /// Adds the picked rows to the values of a request.
    pub(super) fn fill(&self, root: Entity, values: &mut [String]) {
        let Some((drawn, model)) = &self.drawn else {
            return;
        };
        if *drawn != root {
            return;
        }
        for (field, (list, key)) in &self.picks {
            if let Some(row) = model
                .lists
                .get(*list)
                .and_then(|rows| rows.iter().find(|row| row.key == *key))
                && let Some(value) = values.get_mut(*field)
            {
                value.clone_from(&row.value);
            }
        }
    }
}

#[derive(SystemParam)]
pub(super) struct Live<'w, 's> {
    texts: Query<'w, 's, (&'static LiveText, &'static mut Text)>,
    marks: Query<'w, 's, (&'static LiveMark, &'static mut ImageNode)>,
    lists: Query<'w, 's, (&'static Rows, &'static mut List)>,
}

/// Brings the shown body up to date in place, so typing, focus and scrolling stay.
pub(super) fn update(
    mut commands: Commands,
    skins: Res<Skins>,
    window: Res<FormWindow>,
    mut state: ResMut<State>,
    mut live: Live,
) {
    let Some(root) = window.shown.as_ref().map(|shown| shown.root) else {
        return;
    };
    let State {
        model: Some(model),
        drawn,
        picks,
    } = &mut *state
    else {
        return;
    };
    let last = match &*drawn {
        Some((shown, last)) if *shown == root => Some(last),
        _ => {
            picks.clear();
            None
        }
    };
    if last == Some(&*model) {
        return;
    }
    for (part, mut text) in &mut live.texts {
        let value = model.texts.get(part.0).map_or("", String::as_str);
        if text.0 != value {
            value.clone_into(&mut text.0);
        }
    }
    for (part, mut image) in &mut live.marks {
        let on = model.marks.get(part.index).copied().unwrap_or_default();
        let wanted = if on { &skins.checked } else { &skins.unchecked };
        if image.image != *wanted {
            image.image = wanted.clone();
        }
        if on {
            commands.entity(part.row).try_insert(Checked);
        } else {
            commands.entity(part.row).try_remove::<Checked>();
        }
    }
    for (part, mut list) in &mut live.lists {
        let rows = model.lists.get(part.list).map_or(&[][..], Vec::as_slice);
        if last.is_some_and(|last| last.lists.get(part.list).map(Vec::as_slice) == Some(rows)) {
            continue;
        }
        let picked = picks.get(&part.field).filter(|(at, _)| *at == part.list);
        let at = picked.and_then(|(_, key)| rows.iter().position(|row| row.key == *key));
        if picked.is_some() && at.is_none() {
            picks.remove(&part.field);
        }
        let at = at.or_else(|| rows.iter().position(|row| row.chosen));
        if let Some(row) = at.and_then(|at| rows.get(at)) {
            picks.insert(part.field, (part.list, row.key.clone()));
        }
        list.show(rows.len(), at);
    }
    *drawn = Some((root, model.clone()));
}

fn fill_row(
    event: On<FillCell>,
    lists: Query<&Rows>,
    state: Res<State>,
    skins: Res<Skins>,
    mut commands: Commands,
) {
    let Ok(part) = lists.get(event.list) else {
        return;
    };
    let Some(row) = state
        .model
        .as_ref()
        .and_then(|model| model.lists.get(part.list)?.get(event.index))
    else {
        return;
    };
    let line = commands
        .spawn((
            Node {
                width: percent(100.),
                height: percent(100.),
                align_items: AlignItems::Center,
                padding: px(4.).horizontal(),
                column_gap: px(6.),
                ..default()
            },
            Pickable::IGNORE,
            ChildOf(event.cell),
        ))
        .id();
    if let Some(picture) = &row.picture {
        parts::picture(&mut commands, &skins, line, picture, part.icon);
    }
    for (value, width) in row.cells.iter().zip(part.columns) {
        let cell = commands
            .spawn((
                Node {
                    width: if *width > 0. { px(*width) } else { Val::Auto },
                    flex_grow: if *width > 0. { 0. } else { 1. },
                    flex_basis: if *width > 0. { Val::Auto } else { px(0.) },
                    flex_shrink: if *width > 0. { 0. } else { 1. },
                    min_width: px(0.),
                    overflow: Overflow::clip(),
                    ..default()
                },
                Pickable::IGNORE,
                ChildOf(line),
            ))
            .id();
        commands.spawn((
            source::text(value, source::font(skins.font.clone(), false)),
            ChildOf(cell),
        ));
    }
}

fn pick_row(
    event: On<ValueChange<usize>>,
    lists: Query<&Rows>,
    guard: ModalGuard,
    mut state: ResMut<State>,
) {
    let Ok(part) = lists.get(event.source) else {
        return;
    };
    if !guard.allows(event.source) {
        return;
    }
    let key = state
        .model
        .as_ref()
        .and_then(|model| model.lists.get(part.list)?.get(event.value))
        .map(|row| row.key.clone());
    if let Some(key) = key {
        state.picks.insert(part.field, (part.list, key));
    }
}

fn echo(
    event: On<Activate>,
    echoes: Query<&Echo>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    state: Res<State>,
    mut window: ResMut<FormWindow>,
) {
    let Ok(echo) = echoes.get(event.entity) else {
        return;
    };
    let off = state
        .model
        .as_ref()
        .is_some_and(|model| model.marks.get(echo.mark) == Some(&false));
    if !off || !guard.allows(event.entity) || owner.input_locked() {
        return;
    }
    if let Some((root, pending)) = window
        .shown
        .as_ref()
        .map(|shown| (shown.root, shown.pending))
        && !pending
    {
        window.request = Some((root, echo.action));
    }
}

/// The window a body is built for.
#[derive(Clone, Copy)]
pub(super) struct Target {
    pub kind: Kind,
    pub generation: u64,
    pub root: Entity,
    pub pending: bool,
}

/// Places the parts of one body.
pub(super) struct Body<'a, 'w, 's> {
    pub commands: &'a mut Commands<'w, 's>,
    pub skin: &'a Skins,
    pub target: Target,
    pub layout: &'a Layout,
}

pub(super) fn build(mut body: Body, page: Entity, panel: Entity, text: &str) {
    let kind = body.target.kind;
    kind.build(&mut body, page);
    body.status(page, text);
    body.footer(panel);
}

impl Body<'_, '_, '_> {
    pub fn node(&mut self, parent: Entity, node: Node) -> Entity {
        self.commands.spawn((node, ChildOf(parent))).id()
    }

    pub fn row(&mut self, parent: Entity, gap: f32) -> Entity {
        self.node(
            parent,
            Node {
                column_gap: px(gap),
                row_gap: px(5.),
                align_items: AlignItems::Center,
                flex_wrap: FlexWrap::Wrap,
                flex_shrink: 0.,
                ..default()
            },
        )
    }

    /// A column of this width, or as wide as its parent leaves when it is zero.
    pub fn column(&mut self, parent: Entity, width: f32, indent: f32) -> Entity {
        self.node(
            parent,
            Node {
                width: if width > 0. { px(width) } else { Val::Auto },
                flex_grow: if width > 0. { 0. } else { 1. },
                flex_shrink: if width > 0. { 0. } else { 1. },
                min_width: px(0.),
                margin: UiRect::left(px(indent)),
                flex_direction: FlexDirection::Column,
                row_gap: px(5.),
                ..default()
            },
        )
    }

    pub fn label(&mut self, parent: Entity, value: &str) -> Entity {
        self.commands
            .spawn((
                source::text(value, source::font(self.skin.font.clone(), false)),
                ChildOf(parent),
            ))
            .try_insert(TextLayout::default())
            .id()
    }

    /// A text of the model.
    pub fn live(&mut self, parent: Entity, index: usize) -> Entity {
        let entity = self.label(parent, "");
        self.commands.entity(entity).try_insert(LiveText(index));
        entity
    }

    fn control(&mut self, entity: Entity, action: Option<usize>) {
        let Target {
            generation,
            root,
            pending,
            ..
        } = self.target;
        let mut entity = self.commands.entity(entity);
        entity
            .try_insert(Control {
                generation,
                root,
                action,
            })
            .observe(activate);
        if pending && action.is_some() {
            entity.try_insert(InteractionDisabled);
        }
    }

    /// The form's button of this number, if the form offers it now; it grows with its caption.
    pub fn button(&mut self, parent: Entity, action: Option<usize>) -> Option<Entity> {
        let label = match action {
            Some(action) => *self.layout.buttons.get(action)?,
            None => "Close",
        };
        let entity = self
            .commands
            .spawn((
                source::button_width(self.skin.buttons.clone(), Val::Auto),
                ChildOf(parent),
            ))
            .id();
        self.commands
            .entity(entity)
            .entry::<Node>()
            .and_modify(|mut node| {
                node.min_width = px(43.);
                node.padding = px(8.).horizontal();
            });
        self.control(entity, action);
        self.commands.spawn((
            source::button_caption(caption(label), self.skin.font.clone()),
            ChildOf(entity),
        ));
        Some(entity)
    }

    fn marked(&mut self, parent: Entity, label: &str, mark: usize, radio: bool) -> Entity {
        let entity = self
            .commands
            .spawn((
                Button,
                bevy::picking::hover::Hovered::default(),
                TabIndex(0),
                source::checkbox_row(false),
                ChildOf(parent),
            ))
            .id();
        let mark = self
            .commands
            .spawn((
                source::checkbox_indicator(self.skin.unchecked.clone()),
                LiveMark {
                    index: mark,
                    row: entity,
                },
                ChildOf(entity),
            ))
            .id();
        if radio {
            self.commands.entity(mark).try_insert(RadioMark);
        }
        self.label(entity, label);
        entity
    }

    /// A check box or radio row that presses the form's button of this number.
    pub fn check(
        &mut self,
        parent: Entity,
        action: usize,
        mark: usize,
        radio: bool,
    ) -> Option<Entity> {
        let label = *self.layout.buttons.get(action)?;
        let entity = self.marked(parent, caption(label), mark, radio);
        self.control(entity, Some(action));
        Some(entity)
    }

    /// The other radio row of a pair that one form button switches.
    pub fn echo(&mut self, parent: Entity, label: &str, action: usize, mark: usize) {
        if action >= self.layout.buttons.len() {
            return;
        }
        let entity = self.marked(parent, label, mark, true);
        self.commands
            .entity(entity)
            .try_insert(Echo { action, mark })
            .observe(echo);
    }

    /// The text field of this form value.
    pub fn field(&mut self, parent: Entity, index: usize, width: Val) -> Entity {
        let mut editable =
            EditableText::new(self.layout.fields.get(index).map_or("", String::as_str));
        editable.allow_newlines = false;
        editable.max_characters = Some(8192);
        editable.visible_lines = Some(1.);
        self.commands
            .spawn((
                Field(index),
                TextInput,
                editable,
                TabIndex(0),
                source::font(self.skin.font.clone(), false),
                TextColor(source::TEXT_COLOR),
                TextLayout::no_wrap(),
                TextCursorStyle::default(),
                Node {
                    width,
                    height: px(20.),
                    flex_shrink: 0.,
                    padding: UiRect::axes(px(4.), px(3.)),
                    ..default()
                },
                source::frame(self.skin.inset.clone(), [1.; 4]),
                ChildOf(parent),
            ))
            .id()
    }

    /// A list of the model in a box of this height.
    pub fn list(&mut self, parent: Entity, height: f32, cells: Cells, rows: Rows) -> Entity {
        let place = self.node(
            parent,
            Node {
                width: percent(100.),
                height: px(height),
                flex_shrink: 0.,
                flex_direction: FlexDirection::Column,
                ..default()
            },
        );
        let list = parts::list(
            self.commands,
            place,
            ListSpec {
                cells,
                count: 0,
                selected: None,
                remember: None,
            },
        );
        self.commands
            .entity(list)
            .try_insert(rows)
            .observe(fill_row)
            .observe(pick_row);
        list
    }

    pub fn hover(&mut self, entity: Entity, text: &str) {
        self.commands
            .entity(entity)
            .try_insert(HoverText(text.into()));
    }

    pub fn rule(&mut self, parent: Entity) {
        self.commands.spawn((
            Node {
                width: percent(100.),
                height: px(2.),
                flex_shrink: 0.,
                ..default()
            },
            BackgroundColor(Color::srgb_u8(30, 30, 30)),
            Dress::Groove,
            ChildOf(parent),
        ));
    }

    /// The session's answers; a long one scrolls in its own place.
    fn status(&mut self, parent: Entity, text: &str) {
        let place = self.node(
            parent,
            Node {
                width: percent(100.),
                height: px(28.),
                flex_shrink: 0.,
                overflow: Overflow::scroll_y(),
                flex_direction: FlexDirection::Column,
                ..default()
            },
        );
        self.commands.entity(place).try_insert(ScrollArea);
        let summary = self.label(place, text);
        self.commands.entity(summary).try_insert((
            Summary,
            Node {
                width: percent(100.),
                flex_shrink: 0.,
                ..default()
            },
        ));
    }

    /// The line at the bottom: the buttons no part of the body has placed, and Close.
    fn footer(&mut self, panel: Entity) {
        self.rule(panel);
        let footer = self.row(panel, 10.);
        self.commands
            .entity(footer)
            .entry::<Node>()
            .and_modify(|mut node| node.justify_content = JustifyContent::End);
        for action in self.target.kind.footer() {
            self.button(footer, Some(*action));
        }
        self.button(footer, None);
    }
}

/// A form button's caption in the player's language.
fn caption(label: &'static str) -> &'static str {
    let polish = match label {
        "Refresh" => "Odśwież",
        "Close" => "Zamknij",
        "Add name" => "Dodaj gracza",
        "Remove selected" => "Usuń wybranego",
        "Allow everyone" => "Zezwól wszystkim",
        "Allow player list" => "Zezwól graczom z listy",
        "Allow own guild" => "Zezwól własnej gildii",
        "Allow own party" => "Zezwól własnej drużynie",
        "Allow VIP list" => "Zezwól graczom z listy VIP",
        _ => oteryn_client_ui::localization::tr(label),
    };
    local(label, polish)
}
