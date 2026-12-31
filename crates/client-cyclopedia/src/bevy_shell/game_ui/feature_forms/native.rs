//! Window bodies with their own layout for forms that were text and number fields before.
//! The form keeps its data, buttons and requests. A body places the same `Control`s, shows the
//! session's values as lists, marks and pictures, and turns a picked row into the form's value.
use super::super::parts::{self, Cells, FillCell, HoverText, List, ListSpec, Picture};
use super::*;
use crate::bevy_shell::local_art::{controls::RadioMark, skin::Dress};
use crate::play::{PlayLink, PlayView};
use bevy::{
    ui::Checked,
    ui_widgets::{Button, ValueChange},
};
use std::collections::BTreeMap;

mod boss_difficulty;
mod captions;
mod cast;
mod channels;
mod character;
mod cooldowns;
mod effects;
mod exiva;
mod friends;
mod furniture;
mod hotkeys;
pub mod items;
mod memorial;
mod podium;
mod records;
mod returner;
mod tracked;
use captions::caption;
pub use captions::title;

/// One form's own body.
pub struct Window {
    pub width: f32,
    /// The form's buttons at the right end of the window's last line, before Close.
    footer: &'static [usize],
    model: fn(&PlayLink, &FormView, &Held) -> Model,
    build: fn(&mut Body, Entity),
    /// Fits the collected values to the request of one button.
    adjust: Option<fn(usize, &mut Values)>,
}

type Values = BTreeMap<usize, String>;

/// The body of the form with this title, if it has one.
pub fn window(title: &str) -> Option<&'static Window> {
    [
        (tr!("Exiva permissions"), &exiva::WINDOW),
        (tr!("Boss difficulty"), &boss_difficulty::WINDOW),
        (FeatureForm::COOLDOWN_TRACKER_TITLE, &cooldowns::WINDOW),
        (
            crate::play::feature_0150_house_podium::view::TITLE,
            &podium::WINDOW,
        ),
        ("Outfit Memorial", &memorial::WINDOW),
        (tr!("Item hotkeys — Ctrl+Shift+E"), &hotkeys::WINDOW),
        ("Account Friends", &friends::WINDOW),
        (tr!("Welcome-back reward"), &returner::WINDOW),
        (tr!("Conditions — Ctrl+Alt+Shift+C"), &effects::CONDITIONS),
        (tr!("Rest and stamina"), &effects::REST),
        (
            tr!("Battle Instinct — Ctrl+Alt+Shift+B"),
            &effects::BATTLE_INSTINCT,
        ),
        (tr!("Party effects — Ctrl+Alt+Shift+P"), &effects::PARTY),
        (
            tr!("Potion durations — Ctrl+Alt+Shift+T"),
            &effects::POTIONS,
        ),
        (
            tr!("Character effects — Ctrl+Alt+Shift+U"),
            &effects::CHARACTER,
        ),
        ("House furniture", &furniture::WRAP),
        ("Rotate house furniture", &furniture::ROTATE),
        ("Writing and mail", &items::MAIL),
        ("Training", &items::TRAINING),
        ("Timed items", &items::TIMED),
        ("Cast settings", &cast::SETTINGS),
        ("Live cast chat", &cast::CHAT),
        (tr!("Private channels"), &channels::PRIVATE),
        (tr!("Public Channels"), &channels::PUBLIC),
        (tr!("Party Chat"), &channels::PARTY),
        ("Character information", &character::INFO),
        (
            tr!("Character titles — Ctrl+Alt+Shift+Y"),
            &character::TITLES,
        ),
        (
            tr!("Account achievements — Ctrl+Shift+A"),
            &records::ACHIEVEMENTS,
        ),
        ("Rule violation record", &records::SANCTIONS),
        ("Oteryn Premium overview", &records::PREMIUM),
        (tr!("Cyclopedia tracker"), &tracked::WINDOW),
    ]
    .into_iter()
    .find_map(|(known, window)| (known == title).then_some(window))
}

/// A row that counts now, and one that does not.
const GOLD: Color = Color::srgb_u8(247, 215, 110);
const GREY: Color = Color::srgb_u8(136, 136, 136);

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

/// A readable name for the last part of a content key.
fn named(key: &str) -> String {
    let last = key.rsplit([':', '.']).next().unwrap_or(key);
    let words: Vec<String> = last
        .split('_')
        .filter_map(|word| {
            let mut letters = word.chars();
            let first = letters.next()?;
            Some(first.to_uppercase().chain(letters).collect())
        })
        .collect();
    words.join(" ")
}

/// A row of a list. `key` finds the picked row again after new data.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Row {
    pub key: String,
    /// The form values the row stands for, by field number.
    pub values: Vec<(usize, String)>,
    pub picture: Option<Picture>,
    pub cells: Vec<String>,
    pub ink: Option<Color>,
    /// The session's own choice, used until the player picks another row.
    pub chosen: bool,
}

/// Everything a body shows, read from the session each frame.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Model {
    pub status: String,
    pub texts: Vec<String>,
    pub marks: Vec<bool>,
    pub pictures: Vec<Picture>,
    pub lists: Vec<Vec<Row>>,
    /// Form values the window knows by itself; a pick or a choice replaces them.
    pub values: Vec<(usize, String)>,
    /// What a `Choice` sets: a field number and its new value.
    pub choices: Vec<(usize, String)>,
    /// The lowest and the highest number of the small up and down buttons.
    pub limits: [i32; 2],
}

/// What the player chose and has not sent yet.
#[derive(Default)]
pub struct Held {
    /// The key of the picked row by list number.
    picks: BTreeMap<usize, String>,
    /// Chosen values by field number.
    drafts: Values,
    /// The objects in view that a request can name, with their distance; the nearest first.
    around: Vec<(oteryn_session::ItemEntry, u32)>,
}

impl Held {
    /// The value of a field as the next request would send it.
    pub fn value<'a>(&'a self, view: &'a FormView, field: usize) -> &'a str {
        self.drafts
            .get(&field)
            .or_else(|| view.fields.get(field))
            .map_or("", String::as_str)
    }

    /// The row of this list that counts now: the player's, else the session's.
    pub fn row<'a>(&self, list: usize, rows: &'a [Row]) -> Option<(usize, &'a Row)> {
        let rows = || rows.iter().enumerate();
        self.picks
            .get(&list)
            .and_then(|key| rows().find(|(_, row)| row.key == *key))
            .or_else(|| rows().find(|(_, row)| row.chosen))
    }
}

/// Which list of the model a list shows, and how.
#[derive(Component, Clone, Copy)]
pub struct Rows {
    pub list: usize,
    /// The width of each cell; zero takes the rest of the row.
    pub columns: &'static [f32],
    /// The edge of a row's picture.
    pub icon: f32,
}

#[derive(Component)]
pub struct LiveText(pub usize);
#[derive(Component)]
pub(super) struct LiveMark(usize);
/// A row or button that is `Checked` while this mark is on.
#[derive(Component)]
pub(super) struct LiveOn(usize);
#[derive(Component)]
pub(super) struct LivePicture {
    index: usize,
    size: f32,
}
/// Sets a value of the next request without sending anything.
#[derive(Component)]
struct Choice(usize);
/// Counts the number in a field up or down.
#[derive(Component)]
struct Step {
    field: usize,
    by: i32,
}
/// The second choice of a pair that one form button switches; it acts only while it is off.
#[derive(Component)]
pub(super) struct Echo {
    pub(super) action: usize,
    mark: usize,
}

#[derive(Resource, Default)]
pub struct State {
    model: Option<Model>,
    pub drawn: Option<(Entity, Model)>,
    held: Held,
}

impl State {
    /// Reads the shown form's values and puts its status in place of the technical text.
    pub fn read(&mut self, link: &PlayLink, scene: &PlayView, view: &mut FormView) {
        self.model = window(view.title).map(|window| {
            self.held.around = if matches!(view.title, "Writing and mail" | "Training") {
                scene.objects_around()
            } else {
                Vec::new()
            };
            (window.model)(link, view, &self.held)
        });
        if let Some(model) = &self.model {
            view.text.clone_from(&model.status);
        }
    }

    /// Adds the picked rows and the choices to the values of a request.
    pub fn fill(&self, shown: &Shown, action: usize, values: &mut [String]) {
        let Some((drawn, model)) = &self.drawn else {
            return;
        };
        let Some(window) = window(shown.layout.title).filter(|_| *drawn == shown.root) else {
            return;
        };
        let mut chosen: Values = model.values.iter().cloned().collect();
        for (list, rows) in model.lists.iter().enumerate() {
            if let Some((_, row)) = self.held.row(list, rows) {
                chosen.extend(row.values.iter().cloned());
            }
        }
        for (field, value) in &self.held.drafts {
            chosen.insert(*field, value.clone());
        }
        if let Some(adjust) = window.adjust {
            adjust(action, &mut chosen);
        }
        for (field, value) in chosen {
            if let Some(slot) = values.get_mut(field) {
                *slot = value;
            }
        }
    }

    /// The session holds the choices now, and the pressed button may have changed them.
    pub fn sent(&mut self) {
        self.held.drafts.clear();
    }

    /// Chooses a value that has no text field, as the test of a form's rules needs it.
    #[cfg(any(test, feature = "test-support"))]
    pub fn draft(&mut self, field: usize, value: &str) {
        self.held.drafts.insert(field, value.into());
    }
}

#[derive(SystemParam)]
pub struct Live<'w, 's> {
    pub texts: Query<'w, 's, (&'static LiveText, &'static mut Text)>,
    marks: Query<'w, 's, (&'static LiveMark, &'static mut ImageNode)>,
    on: Query<'w, 's, (Entity, &'static LiveOn)>,
    pictures: Query<'w, 's, (Entity, &'static LivePicture)>,
    pub lists: Query<'w, 's, (&'static Rows, &'static mut List)>,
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
        held,
    } = &mut *state
    else {
        return;
    };
    let last = match &*drawn {
        Some((shown, last)) if *shown == root => Some(last),
        _ => {
            *held = Held::default();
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
    let is_on = |mark: usize| model.marks.get(mark) == Some(&true);
    for (part, mut image) in &mut live.marks {
        let wanted = if is_on(part.0) {
            &skins.checked
        } else {
            &skins.unchecked
        };
        if image.image != *wanted {
            image.image = wanted.clone();
        }
    }
    for (entity, part) in &live.on {
        if is_on(part.0) {
            commands.entity(entity).try_insert(Checked);
        } else {
            commands.entity(entity).try_remove::<Checked>();
        }
    }
    for (entity, part) in &live.pictures {
        let wanted = model.pictures.get(part.index);
        if last.is_some_and(|last| last.pictures.get(part.index) == wanted) {
            continue;
        }
        commands.entity(entity).despawn_children();
        if let Some(wanted) = wanted {
            parts::picture(&mut commands, &skins, entity, wanted, part.size);
        }
    }
    for (part, mut list) in &mut live.lists {
        let rows = model.lists.get(part.list).map_or(&[][..], Vec::as_slice);
        if last.is_some_and(|last| last.lists.get(part.list).map(Vec::as_slice) == Some(rows)) {
            continue;
        }
        let at = held.row(part.list, rows).map(|(at, _)| at);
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
        let text = commands
            .spawn((
                source::text(value, source::font(skins.font.clone(), false)),
                ChildOf(cell),
            ))
            .id();
        if let Some(ink) = row.ink {
            commands.entity(text).try_insert(TextColor(ink));
        }
    }
}

/// Puts the value into its text field, or keeps it for the request when it has none.
fn put(
    fields: &mut Query<(&Field, &mut EditableText)>,
    held: &mut Held,
    field: usize,
    value: &str,
) {
    let Some(mut text) = fields
        .iter_mut()
        .find_map(|(at, text)| (at.0 == field).then_some(text))
    else {
        held.drafts.insert(field, value.into());
        return;
    };
    text.pending_edits.clear();
    text.pending_paste = None;
    text.editor_mut().set_text(value);
    text.queue_edit(bevy::text::TextEdit::TextEnd(false));
}

fn pick_row(
    event: On<ValueChange<usize>>,
    lists: Query<&Rows>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    window: Res<FormWindow>,
    mut state: ResMut<State>,
    mut fields: Query<(&Field, &mut EditableText)>,
) {
    let Ok(part) = lists.get(event.source) else {
        return;
    };
    if !guard.allows(event.source) {
        return;
    }
    let row = state
        .model
        .as_ref()
        .and_then(|model| model.lists.get(part.list)?.get(event.value).cloned());
    let Some(row) = row else {
        return;
    };
    if window
        .shown
        .as_ref()
        .is_some_and(|shown| shown.layout.title == "Writing and mail")
        && let Some(play) = &owner.play
        && let Some((field, handle)) = row.values.first()
    {
        // The writing window reads the text of the item that is picked now.
        let typed = fields
            .iter()
            .find_map(|(at, text)| (at.0 == 2).then(|| text.value().to_string()))
            .unwrap_or_default();
        play.link.mail_pick(*field, handle, typed);
    }
    for (field, value) in &row.values {
        // A later pick replaces an earlier choice of the same value.
        state.held.drafts.remove(field);
        if fields.iter().any(|(at, _)| at.0 == *field) {
            put(&mut fields, &mut state.held, *field, value);
        }
    }
    state.held.picks.insert(part.list, row.key);
}

fn choose(
    event: On<Activate>,
    choices: Query<&Choice>,
    guard: ModalGuard,
    mut state: ResMut<State>,
    mut fields: Query<(&Field, &mut EditableText)>,
) {
    let Ok(choice) = choices.get(event.entity) else {
        return;
    };
    if !guard.allows(event.entity) {
        return;
    }
    let value = state
        .model
        .as_ref()
        .and_then(|model| model.choices.get(choice.0).cloned());
    if let Some((field, value)) = value {
        put(&mut fields, &mut state.held, field, &value);
    }
}

fn step(
    event: On<Activate>,
    steps: Query<&Step>,
    guard: ModalGuard,
    mut state: ResMut<State>,
    mut fields: Query<(&Field, &mut EditableText)>,
) {
    let Ok(step) = steps.get(event.entity) else {
        return;
    };
    let Some([low, high]) = state.model.as_ref().map(|model| model.limits) else {
        return;
    };
    if !guard.allows(event.entity) {
        return;
    }
    let now = fields
        .iter()
        .find_map(|(field, text)| (field.0 == step.field).then(|| text.value().to_string()))
        .and_then(|text| text.trim().parse::<i32>().ok())
        .unwrap_or(low);
    let next = now.saturating_add(step.by).min(high).max(low);
    put(&mut fields, &mut state.held, step.field, &next.to_string());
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
pub struct Target {
    pub window: &'static Window,
    pub generation: u64,
    pub root: Entity,
    pub pending: bool,
    /// The body is a page of another window, which has its own Close.
    pub page: bool,
}

/// Places the parts of one body.
pub(super) struct Body<'a, 'w, 's> {
    pub commands: &'a mut Commands<'w, 's>,
    pub skin: &'a Skins,
    pub target: Target,
    pub layout: &'a Layout,
    /// The session's answer at the time of building.
    pub text: &'a str,
}

pub(super) fn build(mut body: Body, page: Entity, panel: Entity) {
    let window = body.target.window;
    (window.build)(&mut body, page);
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

    /// A small button of the window's own, which sends nothing.
    fn plain(&mut self, parent: Entity, label: &str) -> Entity {
        let entity = self
            .commands
            .spawn((
                source::button(self.skin.buttons.clone(), 20.),
                ChildOf(parent),
            ))
            .id();
        self.commands.spawn((
            source::button_caption(label, self.skin.font.clone()),
            ChildOf(entity),
        ));
        entity
    }

    /// A small button that sets the model's choice of this number.
    pub fn choice(&mut self, parent: Entity, label: &str, choice: usize) -> Entity {
        let entity = self.plain(parent, label);
        self.commands
            .entity(entity)
            .try_insert(Choice(choice))
            .observe(choose);
        entity
    }

    /// The buttons that count the number of a field down and up.
    pub fn steps(&mut self, parent: Entity, field: usize) {
        for (label, by) in [("-", -1), ("+", 1)] {
            let entity = self.plain(parent, label);
            self.commands
                .entity(entity)
                .try_insert(Step { field, by })
                .observe(step);
        }
    }

    /// Shows the button pressed while this mark is on.
    pub fn on(&mut self, entity: Entity, mark: usize) {
        self.commands.entity(entity).try_insert(LiveOn(mark));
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
        self.on(entity, mark);
        let image = self
            .commands
            .spawn((
                source::checkbox_indicator(self.skin.unchecked.clone()),
                LiveMark(mark),
                ChildOf(entity),
            ))
            .id();
        if radio {
            self.commands.entity(image).try_insert(RadioMark);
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

    /// A check box or radio row that sets the model's choice of this number.
    pub fn check_choice(
        &mut self,
        parent: Entity,
        label: &str,
        choice: usize,
        mark: usize,
        radio: bool,
    ) -> Entity {
        let entity = self.marked(parent, label, mark, radio);
        self.commands
            .entity(entity)
            .try_insert(Choice(choice))
            .observe(choose);
        entity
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

    /// The names of a list's columns, above the list.
    pub fn header(&mut self, parent: Entity, titles: &[&str], columns: &[f32]) {
        let header = self.row(parent, 6.);
        self.commands
            .entity(header)
            .entry::<Node>()
            .and_modify(|mut node| {
                node.flex_wrap = FlexWrap::NoWrap;
                node.padding = px(4.).horizontal();
            });
        for (title, width) in titles.iter().zip(columns) {
            let cell = self.column(header, *width, 0.);
            self.label(cell, title);
        }
    }

    pub fn hover(&mut self, entity: Entity, text: &str) {
        self.commands
            .entity(entity)
            .try_insert(HoverText(text.into()));
    }

    /// A picture of the model.
    pub fn picture(&mut self, parent: Entity, index: usize, size: f32) -> Entity {
        let entity = self.node(
            parent,
            Node {
                width: px(size),
                height: px(size),
                flex_shrink: 0.,
                ..default()
            },
        );
        self.commands
            .entity(entity)
            .try_insert((LivePicture { index, size }, Pickable::IGNORE));
        entity
    }

    /// A framed part of the window with a caption; returns the column for its content.
    pub fn panel(&mut self, parent: Entity, width: f32, title: &str) -> Entity {
        let panel = self.column(parent, width, 0.);
        self.commands
            .entity(panel)
            .entry::<Node>()
            .and_modify(|mut node| {
                node.border = px(1.).all();
                node.padding = px(5.).all();
            });
        self.commands.entity(panel).try_insert(BorderColor {
            top: Color::srgb_u8(105, 105, 105),
            left: Color::srgb_u8(105, 105, 105),
            right: Color::srgb_u8(34, 34, 34),
            bottom: Color::srgb_u8(34, 34, 34),
        });
        if !title.is_empty() {
            self.label(panel, title);
            self.rule(panel);
        }
        panel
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
    pub fn status(&mut self, parent: Entity, height: f32) {
        let place = self.node(
            parent,
            Node {
                width: percent(100.),
                height: px(height),
                flex_shrink: 0.,
                overflow: Overflow::scroll_y(),
                flex_direction: FlexDirection::Column,
                ..default()
            },
        );
        self.commands.entity(place).try_insert(ScrollArea);
        let summary = self.label(place, self.text);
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
        for action in self.target.window.footer {
            self.button(footer, Some(*action));
        }
        if !self.target.page {
            self.button(footer, None);
        }
    }
}
