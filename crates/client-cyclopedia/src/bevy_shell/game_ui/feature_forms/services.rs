//! Native bodies for the form windows: lists, selectors and check boxes in place of typed row
//! numbers and identifiers. The form registry still opens, orders, closes and submits every
//! window; a body only draws the session's rows and turns the player's choice into the value
//! the form's own field would hold.
use super::{
    super::parts::{self, Cells, Combo, FillCell, List, ListSpec, Picture, TabsSpec},
    *,
};
use crate::bevy_shell::ui::sheet;
use crate::play::PlayLink;
use bevy::ui_widgets::ValueChange;
use oteryn_client_ui::localization::tr;
use std::collections::BTreeMap;

mod animus;
mod arena;
mod boss_rewards;
mod events;
mod guild;
mod hireling;
mod houses;
mod widgets;
#[cfg(any(test, feature = "test-support"))]
pub use widgets::Slot;
pub use widgets::{Body, Line, Portrait};

/// Opens the window of a tab, whatever the player may do there.
type Opener = fn(&PlayLink);
/// A tab: its window, its caption and the opener of that window.
type Tab = (Kind, &'static str, Opener);

const GUILD_TABS: &[Tab] = &[
    (Kind::Guild, "Guild", PlayLink::open_guild),
    (Kind::Bank, "Guild bank", PlayLink::guild_bank_open),
    (Kind::Wars, "Guild wars", PlayLink::guild_war_open),
    (Kind::Guildhall, "Guildhall", PlayLink::guildhall_open),
];

const HOUSE_TABS: &[Tab] = &[
    (
        Kind::MoveOut,
        "House move-out",
        PlayLink::house_move_out_open,
    ),
    (
        Kind::Transfer,
        "House transfer",
        PlayLink::house_transfer_open,
    ),
];

const EVENT_TABS: &[Tab] = &[
    (Kind::Raids, "Raid schedule", PlayLink::raid_schedule_open),
    (Kind::Event, "World events", PlayLink::world_event_open),
    (Kind::Boost, "Daily boost", PlayLink::daily_boost_open),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Guild,
    Bank,
    Wars,
    Guildhall,
    MoveOut,
    Transfer,
    Hirelings,
    Banker,
    Raids,
    Event,
    Boost,
    Arena,
    Animus,
    BossRewards,
}

impl Kind {
    /// The native window of the form with this title.
    pub fn of(title: &str) -> Option<Self> {
        Some(match title {
            title if title == tr!("Guild") => Self::Guild,
            title if title == tr!("Hireling management") => Self::Hirelings,
            title if title == tr!("Banker Hireling") => Self::Banker,
            title if title == tr!("World events") => Self::Event,
            title if title == tr!("Daily boost (Ctrl+Alt+Shift+D)") => Self::Boost,
            title if title == tr!("Arenas — Ctrl+Shift+Z") => Self::Arena,
            title if title == tr!("Animus Mastery — Ctrl+Alt+Shift+A") => Self::Animus,
            title if title == tr!("Boss rewards") => Self::BossRewards,
            "Raid schedule" => Self::Raids,
            "Guild bank" => Self::Bank,
            "Guild wars" => Self::Wars,
            "Guildhall leadership" => Self::Guildhall,
            "House move-out" => Self::MoveOut,
            "House transfer" => Self::Transfer,
            _ => return None,
        })
    }

    fn tabs(self) -> &'static [Tab] {
        match self {
            Self::Guild | Self::Bank | Self::Wars | Self::Guildhall => GUILD_TABS,
            Self::MoveOut | Self::Transfer => HOUSE_TABS,
            Self::Raids | Self::Event | Self::Boost => EVENT_TABS,
            Self::Hirelings | Self::Banker | Self::Arena | Self::Animus | Self::BossRewards => &[],
        }
    }

    fn body(self, body: &mut Body) {
        match self {
            Self::Guild => guild::members(body),
            Self::Bank => guild::bank(body),
            Self::Wars => guild::wars(body),
            Self::Guildhall => guild::leadership(body),
            Self::MoveOut => houses::move_out(body),
            Self::Transfer => houses::transfer(body),
            Self::Hirelings => hireling::management(body),
            Self::Banker => hireling::banker(body),
            Self::Raids => events::raids(body),
            Self::Event => events::world(body),
            Self::Boost => events::boost(body),
            Self::Arena => arena::body(body),
            Self::Animus => animus::body(body),
            Self::BossRewards => boss_rewards::body(body),
        }
    }

    fn content(self, link: &PlayLink) -> Content {
        match self {
            Self::Guild => guild::members_content(link),
            Self::Bank => guild::bank_content(link),
            Self::Wars => guild::wars_content(link),
            Self::Guildhall => guild::leadership_content(link),
            Self::MoveOut => houses::move_out_content(link),
            Self::Transfer => houses::transfer_content(link),
            Self::Hirelings => hireling::management_content(link),
            Self::Banker => hireling::banker_content(link),
            Self::Raids => events::raids_content(link),
            Self::Event => events::world_content(link),
            Self::Boost => events::boost_content(link),
            Self::Arena => arena::content(link),
            Self::Animus => animus::content(link),
            Self::BossRewards => boss_rewards::content(link),
        }
    }

    /// Whether this button acts on the row chosen in this list.
    fn uses(self, slot: usize, action: usize) -> bool {
        match self {
            Self::Guild => guild::uses(slot, action),
            _ => true,
        }
    }

    /// The button a choice in this list stands for: the window presses it itself.
    fn presses(self, slot: usize) -> Option<usize> {
        match self {
            Self::Hirelings if slot == hireling::HIRELINGS => Some(hireling::SELECT),
            Self::BossRewards if slot == boss_rewards::BOSSES => Some(boss_rewards::BROWSE),
            _ => None,
        }
    }

    /// Whether the choices are a draft of the values the session holds, so that new values of
    /// the session replace them.
    fn drafts(self) -> bool {
        self == Self::Hirelings
    }

    /// A choice the session itself keeps goes there at once.
    fn chosen(self, slot: usize, row: &Row, link: &PlayLink) {
        if self == Self::Guildhall && slot == 0 {
            guild::choose_successor(row, link);
        }
    }
}

/// The caption of a form window; a native one is translated and names no key.
pub fn caption(title: &'static str) -> &'static str {
    match Kind::of(title) {
        Some(Kind::Event) => tr!("World events"),
        Some(Kind::Boost) => tr!("Daily boost"),
        Some(Kind::Arena) => tr!("Arenas"),
        Some(Kind::Animus) => tr!("Animus Mastery"),
        Some(_) => tr(title),
        None => title,
    }
}

/// The picture of a boss: a boss room shows the creature of the same name.
fn boss_picture(key: &str) -> Picture {
    Picture::Creature(
        key.strip_prefix("oteryn:boss.")
            .map_or_else(|| key.to_owned(), |name| format!("oteryn:creature.{name}")),
    )
}

/// What a chosen row of a list or selector is good for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Usage {
    /// The list only shows its rows.
    #[default]
    Shown,
    /// The submitted form carries the row's value in this field.
    Value(usize),
    /// As `Value`, for a selector: it shows its first row until the player chooses.
    Selector(usize),
    /// A selector whose value the window joins with others to one value of the form.
    Part,
    /// The row's value goes into the text field of this number, where the player can still edit it.
    Fills(usize),
}

/// One row: what it stands for, the value its field gets and the texts of its columns.
#[derive(Clone, Debug, Default, PartialEq)]
struct Row {
    /// Stays the same when a new page moves the row.
    id: String,
    value: String,
    cells: Vec<String>,
    picture: Picture,
    /// A colour that fills the cell.
    colour: Option<[u8; 3]>,
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Rows {
    usage: Usage,
    rows: Vec<Row>,
    /// The row that counts as chosen until the player chooses.
    start: Option<usize>,
    /// The choice the session keeps; otherwise the window remembers the player's.
    chosen: Option<String>,
}

/// Everything a native window shows of the session: its texts and its lists, by number.
#[derive(Clone, Debug, Default, PartialEq)]
struct Content {
    lines: Vec<String>,
    lists: Vec<Rows>,
}

/// The window's own state: the rows it draws and the player's choices by row identity.
#[derive(Resource, Default)]
pub struct Native {
    kind: Option<Kind>,
    pub root: Option<Entity>,
    /// The session's values the drafts began with.
    fields: Vec<String>,
    picks: BTreeMap<usize, String>,
    content: Content,
}

impl Native {
    /// The texts and rows of the window, for a test client without a layout.
    #[cfg(any(test, feature = "test-support"))]
    pub fn lines(&self) -> Vec<String> {
        let rows = self.content.lists.iter().flat_map(|list| &list.rows);
        let texts = self.content.lines.iter().flat_map(|text| text.lines());
        texts
            .map(str::to_owned)
            .chain(rows.map(|row| row.cells.join(" | ")))
            .collect()
    }

    /// Where the chosen row of this list stands now.
    fn at(&self, content: &Content, slot: usize) -> Option<usize> {
        let list = content.lists.get(slot)?;
        let wanted = list.chosen.as_ref().or_else(|| self.picks.get(&slot));
        let first = matches!(list.usage, Usage::Selector(_)).then_some(0);
        let start = list
            .start
            .or(first)
            .filter(|start| *start < list.rows.len());
        wanted
            .and_then(|wanted| list.rows.iter().position(|row| row.id == *wanted))
            .or(start)
    }

    /// The value of the chosen row of this list, or nothing.
    fn value(&self, content: &Content, slot: usize) -> String {
        self.at(content, slot)
            .and_then(|index| content.lists.get(slot)?.rows.get(index))
            .map(|row| row.value.clone())
            .unwrap_or_default()
    }

    /// Puts the chosen rows into the values of the form, as the session lists them now.
    pub fn values(&self, title: &str, action: usize, link: &PlayLink, values: &mut [String]) {
        let Some(kind) = Kind::of(title).filter(|kind| self.kind == Some(*kind)) else {
            return;
        };
        let content = kind.content(link);
        for (slot, list) in content.lists.iter().enumerate() {
            let (Usage::Value(field) | Usage::Selector(field)) = list.usage else {
                continue;
            };
            if !kind.uses(slot, action) {
                continue;
            }
            if let Some(value) = values.get_mut(field) {
                *value = self.value(&content, slot);
            }
        }
        if kind == Kind::MoveOut
            && let Some(due) = values.get_mut(houses::DUE)
        {
            *due = houses::due(houses::DATE.map(|slot| self.value(&content, slot)));
        }
    }
}

/// Builds the window's body; `update` fills it with the session's rows in the same frame.
pub(super) fn build(kind: Kind, body: &mut Body) {
    if !kind.tabs().is_empty() {
        body.tabs(kind);
    }
    kind.body(body);
}

type Lists<'w, 's> = Query<'w, 's, (&'static widgets::Slot, &'static mut List)>;
type Combos<'w, 's> = Query<'w, 's, (&'static widgets::Slot, &'static mut Combo)>;

/// Redraws only what the session changed; editors and scroll positions stay as they are.
pub(super) fn update(
    owner: NonSend<HostOwner>,
    window: Res<FormWindow>,
    mut state: ResMut<Native>,
    mut lines: Query<(&Line, &mut Text)>,
    mut lists: Lists,
    mut combos: Combos,
) {
    let shown = window.shown.as_ref().and_then(|shown| {
        shown.layout.host.window_form()?;
        let kind = Kind::of(shown.layout.title)?;
        Some((shown.root, kind, &shown.layout.fields))
    });
    let (Some((root, kind, fields)), Some(play)) = (shown, &owner.play) else {
        if state.kind.is_some() {
            *state = Native::default();
        }
        return;
    };
    if state.kind != Some(kind) {
        *state = Native {
            kind: Some(kind),
            ..default()
        };
    }
    if kind.drafts() && state.fields != *fields {
        state.picks.clear();
        state.fields.clone_from(fields);
    }
    let content = kind.content(&play.link);
    // The session dropped the choice it kept: the row is free to be chosen again.
    for (slot, list) in content.lists.iter().enumerate() {
        let kept = state.content.lists.get(slot);
        if list.chosen.is_none() && kept.is_some_and(|kept| kept.chosen.is_some()) {
            state.picks.remove(&slot);
        }
    }
    if state.root == Some(root) && state.content == content {
        return;
    }
    state.root = Some(root);
    for (Line(line), mut text) in &mut lines {
        let wanted = content.lines.get(*line).map_or("", String::as_str);
        if text.0 != wanted {
            wanted.clone_into(&mut text.0);
        }
    }
    for (slot, mut list) in &mut lists {
        let count = content.lists.get(slot.0).map_or(0, |list| list.rows.len());
        list.show(count, state.at(&content, slot.0));
    }
    for (slot, mut combo) in &mut combos {
        let rows = content.lists.get(slot.0).map_or(&[][..], |list| &list.rows);
        let options: Vec<String> = rows
            .iter()
            .map(|row| row.cells.first().cloned().unwrap_or_default())
            .collect();
        let selected = state.at(&content, slot.0).unwrap_or(0);
        if combo.options != options || combo.selected != selected {
            combo.options = options;
            combo.selected = selected;
        }
    }
    state.content = content;
}

/// A field that no longer reads what its row put there frees the row: a click fills it again.
pub(super) fn unpick(
    mut state: ResMut<Native>,
    fields: Query<(&Field, &EditableText), Changed<EditableText>>,
    mut lists: Lists,
) {
    for (field, text) in &fields {
        for (slot, mut list) in &mut lists {
            let edited = state.content.lists.get(slot.0).is_some_and(|rows| {
                rows.usage == Usage::Fills(field.0)
                    && state.picks.get(&slot.0).is_some_and(|picked| {
                        rows.rows
                            .iter()
                            .any(|row| row.id == *picked && text.value() != row.value.as_str())
                    })
            });
            if edited {
                state.picks.remove(&slot.0);
                list.show(state.content.lists[slot.0].rows.len(), None);
            }
        }
    }
}

/// The player chose a row of a list or of a selector.
fn picked(
    event: On<ValueChange<usize>>,
    slots: Query<&widgets::Slot>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    mut state: ResMut<Native>,
    mut window: ResMut<FormWindow>,
    mut fields: Query<(&Field, &mut EditableText)>,
) {
    let Ok(slot) = slots.get(event.source).map(|slot| slot.0) else {
        return;
    };
    if !guard.allows(event.source) || owner.input_locked() {
        return;
    }
    let Some((usage, row)) = state
        .content
        .lists
        .get(slot)
        .and_then(|list| Some((list.usage, list.rows.get(event.value)?.clone())))
    else {
        return;
    };
    let waits = window.shown.as_ref().is_some_and(|shown| shown.pending);
    if waits && state.kind.is_some_and(|kind| kind.presses(slot).is_some()) {
        // Every other button acts on the row the session holds, so the choice waits as they do.
        state.root = None;
        return;
    }
    state.picks.insert(slot, row.id.clone());
    if let Usage::Fills(wanted) = usage {
        for (field, mut text) in &mut fields {
            if field.0 == wanted {
                write(&mut text, &row.value);
            }
        }
    }
    if let (Some(kind), Some(play)) = (state.kind, &owner.play) {
        kind.chosen(slot, &row, &play.link);
        if let (Some(action), Some(root)) = (kind.presses(slot), state.root) {
            window.request = Some((root, action));
        }
    }
}

fn write(text: &mut EditableText, value: &str) {
    text.pending_edits.clear();
    text.pending_paste = None;
    text.editor_mut().set_text(value);
    text.queue_edit(bevy::text::TextEdit::TextEnd(false));
}

/// Draws a row that came into view: its picture and one clipped text for each column.
fn fill(
    event: On<FillCell>,
    lists: Query<(&widgets::Slot, &widgets::Columns)>,
    state: Res<Native>,
    skins: Res<Skins>,
    mut commands: Commands,
) {
    let Ok((slot, columns)) = lists.get(event.list) else {
        return;
    };
    let Some(row) = state
        .content
        .lists
        .get(slot.0)
        .and_then(|list| list.rows.get(event.index))
    else {
        return;
    };
    if row.picture != Picture::None {
        parts::picture(&mut commands, &skins, event.cell, &row.picture, columns.1);
    }
    if let Some([red, green, blue]) = row.colour {
        commands.spawn((
            sheet::styled(
                "service.colour",
                Node {
                    width: percent(100.),
                    height: percent(100.),
                    ..default()
                },
            ),
            BackgroundColor(Color::srgb_u8(red, green, blue)),
            Pickable::IGNORE,
            ChildOf(event.cell),
        ));
    }
    for (text, width) in row.cells.iter().zip(columns.0) {
        widgets::cell(&mut commands, &skins, event.cell, text, *width);
    }
}

/// A tab opens its own window in the place of the shown one.
fn switched(
    event: On<ValueChange<usize>>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    mut window: ResMut<FormWindow>,
) {
    let (Some(shown), Some(play)) = (&window.shown, &owner.play) else {
        return;
    };
    if !guard.allows(event.source) || owner.input_locked() {
        return;
    }
    let Some(here) = shown.layout.host.window_form() else {
        return;
    };
    let Some((wanted, _, open)) =
        Kind::of(shown.layout.title).and_then(|kind| kind.tabs().get(event.value))
    else {
        return;
    };
    let target = FeatureForm::all()
        .iter()
        .position(|form| Kind::of(form.title(&play.link)) == Some(*wanted));
    let Some((index, form)) =
        target.and_then(|index| Some((index, FeatureForm::all().get(index).copied()?)))
    else {
        return;
    };
    open(&play.link);
    // A window the session does not open leaves this one as it is.
    if !play.link.feature_form_view(form).open {
        return;
    }
    window.request = None;
    window.order.retain(|at| *at != index);
    window.order.push(index);
    play.link.feature_form_close(here);
}

/// The rows of every list for a test, one line for each, also where they are out of view.
#[cfg(any(test, feature = "test-support"))]
pub fn listed(app: &App) -> String {
    let lists = &app.world().resource::<Native>().content.lists;
    let rows = lists.iter().flat_map(|list| &list.rows);
    let lines: Vec<String> = rows.map(|row| row.cells.join(" ")).collect();
    lines.join("\n")
}

/// The choice of a test: the row whose value the form's field of this number would carry.
#[cfg(any(test, feature = "test-support"))]
pub fn pick(app: &mut App, field: usize, value: &str) {
    let mut state = app.world_mut().resource_mut::<Native>();
    let state = &mut *state;
    for (slot, list) in state.content.lists.iter().enumerate() {
        if ![Usage::Value(field), Usage::Selector(field)].contains(&list.usage) {
            continue;
        }
        state.picks.remove(&slot);
        if let Some(row) = list.rows.iter().find(|row| row.value == value) {
            state.picks.insert(slot, row.id.clone());
        }
    }
    // The next frame shows the choice.
    state.root = None;
}
