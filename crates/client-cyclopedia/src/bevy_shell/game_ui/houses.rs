//! The Houses tab of the Cyclopedia (`tab/house/house.otui`): the town, state and order above,
//! the entrance map with the details of the chosen house on the left and the list on the right.
//! A form for a bid, a move-out, a transfer or the access lists takes the place of the list.
#[path = "houses/captions.rs"]
pub mod captions;
#[path = "houses/drive.rs"]
mod drive;
#[path = "houses/forms.rs"]
mod forms;
#[path = "houses/ground.rs"]
pub mod ground;
#[path = "houses/rows.rs"]
pub mod rows;
#[path = "houses/show.rs"]
mod show;
#[path = "houses/widgets.rs"]
mod widgets;

use crate::{
    bevy_shell::{
        controls::WindowRequest,
        game_ui::{cyclopedia_frame::comma, modal::ModalGuard, parts::Answer},
        owner::HostOwner,
        ui::Skins,
    },
    play::feature_0049_house::state::{Panel, SpellList},
};
use bevy::{
    input::keyboard::KeyboardInput,
    input_focus::InputFocus,
    prelude::*,
    text::EditableText,
    ui_widgets::{Activate, ValueChange},
};
use oteryn_client_runtime::raw_feature::FeatureCommand;
use oteryn_client_ui::{
    house::{
        MapHouse, format_ownership_date, map_houses, parse_ownership_date, sale::Confirmation,
    },
    localization::{Language, current},
};
use oteryn_client_ui_bevy as source;
use rows::{Act, Card, Date, Filter, House, Line, Terms};
use std::time::Instant;
use widgets::View;

/// What the open form holds.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Draft {
    bid: String,
    price: String,
    owner: String,
    date: Date,
    /// The guest list, the subowner list or the list of a door.
    list: usize,
    /// "x y floor" of the door the player stands at.
    door: String,
    /// The door is the one in front of the player, as a spell takes it.
    ahead: bool,
    /// The player's own cell, which has the door of the spell if the cell in front has none.
    here: Option<String>,
}

/// The command whose answer the tab waits for.
#[derive(Clone, Debug)]
enum Sent {
    Town,
    Bid(FeatureCommand, String),
    /// The house of an accepted bid, whose auction the session reads again.
    Refresh(String),
    Sale(Act),
    List(FeatureCommand),
    Save(FeatureCommand),
}

/// What Yes does.
#[derive(Clone, Debug)]
enum Asked {
    Bid(u64),
    Sale(Act, Confirmation),
    Players,
}

/// The second command of an access list. It follows the first one, the window open or not.
pub struct Ranks {
    house: String,
    subowners: bool,
    text: String,
}

#[derive(Resource, Default)]
pub struct HouseWindow {
    generation: Option<u64>,
    open: bool,
    pub view: Option<View>,
    language: Option<Language>,
    /// The client's answers and refusals in this frame.
    panel: Panel,
    activity: Option<u64>,
    pub filter: Filter,
    pub lines: Vec<Line>,
    /// The lines are to be built again, and the list to be drawn again.
    stale: bool,
    repaint: bool,
    chosen: Option<String>,
    pub map: Vec<MapHouse>,
    /// The town and the player's own houses are still to be asked for.
    pub query: bool,
    pub own: bool,
    /// The access list a spell opened, until the houses of its town are here.
    wanted: Option<SpellList>,
    pub form: Option<Act>,
    draft: Draft,
    /// Counts the forms, so that a new one is drawn.
    drawing: u32,
    /// The access list of the form is still to be read, and has been read.
    read_list: bool,
    list_loaded: bool,
    /// The players and the guilds of that list as the server sent them.
    loaded: [String; 2],
    /// The guilds and ranks to save after the players of the subowner or guest list.
    pub ranks: Option<Ranks>,
    /// A pressed button of the form waits these frames for the typed text.
    pub act: Option<(Act, u8)>,
    asked: Option<Asked>,
    pub question: Option<Entity>,
    sent: Option<Sent>,
    notice: String,
    /// The server's time of the last list of own houses and when it came.
    received: Option<(i64, Instant)>,
    /// The minute the shown auctions were drawn in.
    minute: i64,
    pub shown: show::Shown,
    /// Whether the account has Premium time; unknown until the server has told.
    premium: Option<bool>,
}
impl HouseWindow {
    pub(in crate::bevy_shell::game_ui) fn is_open(&self, generation: u64) -> bool {
        self.open && self.generation == Some(generation)
    }
    /// Whether the tab uses the list of houses, or still saves an access list with it.
    pub(in crate::bevy_shell::game_ui) fn busy(&self) -> bool {
        self.open || self.sent.is_some() || self.ranks.is_some()
    }
    /// Opens or closes the tab; it always opens with the player's own houses.
    pub fn navigate(&mut self, open: bool, generation: u64) {
        let ranks = (self.ranks.take()).filter(|_| self.generation == Some(generation));
        // The player still learns how a list that is on its way was saved.
        let saving =
            self.generation == Some(generation) && matches!(self.sent, Some(Sent::Save(_)));
        let (sent, activity) = if ranks.is_some() || saving {
            (self.sent.take(), self.activity)
        } else {
            (None, None)
        };
        *self = Self {
            generation: Some(generation),
            open,
            view: self.view,
            language: self.language,
            question: self.question,
            shown: std::mem::take(&mut self.shown),
            own: true,
            ranks,
            sent,
            activity,
            stale: true,
            repaint: true,
            ..Self::default()
        };
    }
    /// Opens the tab at the town of the house whose access list a spell opened.
    fn open_spell_list(&mut self, list: SpellList, generation: u64) {
        self.navigate(true, generation);
        self.filter.town = rows::town_number(list.town);
        self.query = self.filter.town != 0;
        self.wanted = Some(list);
    }
    pub fn house(&self) -> Option<&House> {
        let chosen = self.chosen.as_ref()?;
        self.lines.iter().find_map(|line| match line {
            Line::House(house) if house.id == *chosen => Some(house.as_ref()),
            _ => None,
        })
    }
    /// The server's time now, by its last list; its dates are compared with this one.
    fn now(&self) -> i64 {
        self.received
            .filter(|_| self.panel.ownership.model.data().is_some())
            .map_or_else(clock, |received| server_time(received, Instant::now()))
    }
    fn open_form(&mut self, act: Act, door: String) {
        let limit = self.house().and_then(|house| house.limit).unwrap_or(0);
        self.draft = Draft {
            bid: limit.to_string(),
            price: "0".into(),
            date: Date::tomorrow(self.now()),
            door,
            ..Draft::default()
        };
        self.form = Some(act);
        self.drawing = self.drawing.wrapping_add(1);
        self.read_list = act == Act::Lists;
        self.list_loaded = false;
        self.act = None;
        self.asked = None;
        self.notice.clear();
    }
    fn close_form(&mut self) {
        self.form = None;
        self.act = None;
        self.asked = None;
        self.read_list = false;
        self.list_loaded = false;
    }
}

/// What the server's clock shows at `at`, by a time it sent and when that came.
fn server_time((sent, came): (i64, Instant), at: Instant) -> i64 {
    let passed = at.saturating_duration_since(came).as_millis();
    sent.saturating_add(i64::try_from(passed).unwrap_or(i64::MAX))
}

fn clock() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|duration| i64::try_from(duration.as_millis()).ok())
        .unwrap_or(0)
}

pub fn install(app: &mut App) {
    app.init_resource::<HouseWindow>()
        .init_resource::<ground::Picture>()
        .init_resource::<crate::bevy_shell::game_ui::cyclopedia_map::terrain::Cache>()
        .add_systems(
            Update,
            (
                keyboard,
                window,
                drive::drive,
                forms::submit,
                show::show,
                ground::draw,
            )
                .chain(),
        );
}

pub fn keyboard(
    mut events: MessageReader<KeyboardInput>,
    focus: Res<InputFocus>,
    // The chat field has the keyboard for most of the game; it does not hold the window back.
    editors: Query<
        (),
        (
            With<EditableText>,
            Without<crate::bevy_shell::input::ChatComposer>,
        ),
    >,
    guard: ModalGuard,
    mut owner: NonSendMut<HostOwner>,
    mut state: ResMut<HouseWindow>,
) {
    // Counting reads every press, so none is left for the next frame.
    let close = events
        .read()
        .filter(|event| {
            event.key_code == KeyCode::Escape
                && event.state == bevy::input::ButtonState::Pressed
                && !event.repeat
        })
        .count()
        > 0;
    let generation = owner.generation();
    let asked = owner.take_window_request(WindowRequest::Close("houses"));
    if asked || close && state.view.is_some_and(|view| guard.allows(view.overlay)) {
        if let Some(play) = &owner.play {
            play.link.cancel_house_ownership_open_read();
        }
        state.navigate(false, generation);
    }
    let requested = owner.take_house_request();
    if requested
        && !state.open
        && !owner.input_locked()
        && !guard.locks_input()
        && focus.get().is_none_or(|entity| !editors.contains(entity))
        && owner
            .play
            .as_ref()
            .is_some_and(|play| !play.view.gameplay_input_blocked(&play.link))
    {
        state.navigate(true, generation);
    }
    // The player may still write in the chat, where the words of the spell were typed.
    if !owner.input_locked()
        && (state.open || !guard.locks_input())
        && let Some(play) = &owner.play
        && !play.view.gameplay_input_blocked(&play.link)
        && let Some(list) = play.link.take_house_spell_list()
    {
        state.open_spell_list(list, generation);
    }
}

/// Opens and closes the window with the state. A new language builds it again.
pub fn window(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    skins: Res<Skins>,
    mut state: ResMut<HouseWindow>,
    mut focus: ResMut<InputFocus>,
    parents: Query<&ChildOf>,
) {
    let generation = owner.generation();
    if state.open && (state.generation != Some(generation) || owner.play.is_none()) {
        state.navigate(false, generation);
    }
    if let Some(view) = state.view
        && !(state.open && state.language == Some(current()))
    {
        if focus.get().is_some_and(|focused| {
            parents
                .iter_ancestors(focused)
                .any(|root| root == view.overlay)
        }) {
            focus.clear();
        }
        commands.entity(view.overlay).try_despawn();
        state.view = None;
        state.act = None;
        state.asked = None;
    }
    if state.open && state.view.is_none() {
        state.language = Some(current());
        state.shown = show::Shown::default();
        state.repaint = true;
        if let Some(play) = &owner.play {
            // Without Premium time nobody may bid on a house.
            play.link.premium_overview_refresh();
        }
        state.view = Some(widgets::build(
            &mut commands,
            &skins,
            generation,
            state.filter,
        ));
    }
}

/// Whether a control of the tab may act now.
fn ready(owner: &HostOwner, state: &HouseWindow, guard: &ModalGuard, entity: Entity) -> bool {
    state.open
        && state.view.is_some()
        && state.generation == Some(owner.generation())
        && owner.play.is_some()
        && !owner.input_locked()
        && guard.allows(entity)
}

fn pressed(
    event: On<Activate>,
    acts: Query<&Act>,
    owner: NonSend<HostOwner>,
    mut state: ResMut<HouseWindow>,
    guard: ModalGuard,
) {
    if !ready(&owner, &state, &guard, event.entity) {
        return;
    }
    let (Ok(act), Some(play)) = (acts.get(event.entity), &owner.play) else {
        return;
    };
    match *act {
        Act::Back => {
            state.close_form();
            state.notice.clear();
        }
        Act::KeepHouse | Act::Submit | Act::RemovePlayers => state.act = Some((*act, 1)),
        act => {
            let at = play.view.own_position();
            state.open_form(act, format!("{} {} {}", at.x, at.y, at.floor));
        }
    }
}

/// The three combo boxes above the list.
#[derive(Clone, Copy, Component, Debug, PartialEq, Eq)]
enum Above {
    Town,
    State,
    Sort,
}

fn filtered(
    event: On<ValueChange<usize>>,
    boxes: Query<&Above>,
    owner: NonSend<HostOwner>,
    mut state: ResMut<HouseWindow>,
    guard: ModalGuard,
) {
    if !ready(&owner, &state, &guard, event.source) {
        return;
    }
    match boxes.get(event.source) {
        Ok(Above::Town) => {
            // `Cyclopedia.selectTown` asks the server each time.
            state.filter.town = event.value;
            state.query = event.value != 0;
            state.own = event.value == 0;
            state.close_form();
            state.notice.clear();
        }
        Ok(Above::State) => state.filter.state = event.value,
        Ok(Above::Sort) => state.filter.sort = event.value,
        Err(_) => return,
    }
    state.stale = true;
}

/// Radio buttons: a click on the chosen one leaves it chosen.
#[derive(Clone, Copy, Component, Debug, PartialEq, Eq)]
pub struct Kind {
    pub guildhalls: bool,
}

fn kind_chosen(
    event: On<ValueChange<bool>>,
    kinds: Query<&Kind>,
    owner: NonSend<HostOwner>,
    mut state: ResMut<HouseWindow>,
    guard: ModalGuard,
) {
    if ready(&owner, &state, &guard, event.source)
        && let Ok(kind) = kinds.get(event.source)
    {
        state.filter.guildhalls = kind.guildhalls;
        state.stale = true;
    }
}

fn row_chosen(
    event: On<ValueChange<usize>>,
    owner: NonSend<HostOwner>,
    mut state: ResMut<HouseWindow>,
    guard: ModalGuard,
) {
    if !ready(&owner, &state, &guard, event.source) {
        return;
    }
    let line = state.lines.get(event.value).cloned();
    match (line, &owner.play) {
        (Some(Line::House(house)), _) => state.chosen = Some(house.id),
        (Some(Line::Page(direction)), Some(play)) => {
            if let Some(activity) = state.activity {
                play.link
                    .house_ownership_page_bound(activity, &state.panel.ownership, direction);
            }
            // The line is no house: the list goes back to the chosen one.
            state.repaint = true;
        }
        _ => {}
    }
}

/// The Yes or No of the question before a command.
fn answered(event: On<Answer>, owner: NonSend<HostOwner>, mut state: ResMut<HouseWindow>) {
    state.question = None;
    let (Some(asked), Some(play)) = (state.asked.take(), &owner.play) else {
        return;
    };
    let link = &play.link;
    if let Asked::Sale(act, review) = asked {
        link.house_ownership_confirm(review, event.yes);
        if event.yes {
            let model = link.house_ownership_panel().model;
            if model.pending() {
                state.sent = Some(Sent::Sale(act));
            } else {
                state.notice = model.feedback;
            }
        }
        return;
    }
    if !event.yes || play.view.gameplay_input_blocked(link) {
        return;
    }
    match asked {
        Asked::Bid(limit) => {
            let house = state.chosen.clone().unwrap_or_default();
            state.change(link, 2, |fields| fields[3] = limit.to_string());
            if let Some(command) = link.house_panel().model.pending
                && state.notice.is_empty()
            {
                state.sent = Some(Sent::Bid(command, house));
            }
        }
        Asked::Players => {
            let guild = state.panel.model.guild_acl_selected;
            let door = state.draft.door.clone();
            let selection = match state.draft.list {
                0 => 3,
                1 => 4,
                _ if guild => 19,
                _ => 5,
            };
            state.change(link, selection, |fields| {
                fields[4].clear();
                fields[5] = door;
            });
            state.saving(link);
        }
        Asked::Sale(..) => {}
    }
}

impl HouseWindow {
    /// Sends a change of the chosen house, or says why it was not sent.
    fn change(
        &mut self,
        link: &crate::play::PlayLink,
        selection: usize,
        fill: impl FnOnce(&mut [String; 8]),
    ) {
        self.notice.clear();
        let panel = link.house_panel();
        if panel.model.pending.is_some() {
            // The answer on its way speaks for itself; a line here would move the buttons twice.
            return;
        }
        if self.chosen.is_none() || panel.model.house_at(&panel.fields[2]) != self.chosen.as_deref()
        {
            self.notice = captions::caption("The server refused the action").into();
            return;
        }
        let mut fields = panel.fields.clone();
        fill(&mut fields);
        // The player has confirmed; the session wants the word.
        fields[6] = "CONFIRM".into();
        let taken = link.house_submit(
            panel.activity_revision,
            &panel.model,
            &panel.fields,
            fields,
            selection,
        );
        let model = link.house_panel().model;
        if !taken {
            self.notice = captions::caption("The server refused the action").into();
        } else if model.pending.is_none() {
            self.notice = model.feedback;
        }
    }
    /// Waits for the answer to a changed access list.
    fn saving(&mut self, link: &crate::play::PlayLink) {
        if self.notice.is_empty()
            && let Some(command) = link.house_panel().model.pending
        {
            self.sent = Some(Sent::Save(command));
        }
    }
}

#[cfg(test)]
#[test]
fn the_time_of_the_server_goes_on_while_the_window_is_open() {
    let came = Instant::now();
    let later = came + std::time::Duration::from_mins(90);
    assert_eq!(server_time((1_000, came), later), 5_401_000);
    assert_eq!(server_time((1_000, later), came), 1_000);
}

#[cfg(test)]
#[test]
fn a_change_during_a_question_adds_no_line_to_the_houses() {
    let (link, _commands, _outbox) = crate::play::play_channel();
    link.bevy_house_list_fixture();
    let panel = link.house_panel();
    let fields = panel.fields.clone();
    let revision = panel.activity_revision;
    assert!(link.house_submit(revision, &panel.model, &panel.fields, fields, 0));
    let asked = link.house_panel().model.pending;
    assert!(asked.is_some());
    let mut state = HouseWindow::default();
    state.change(&link, 2, |fields| fields[3] = "1000".into());
    assert_eq!(state.notice, "");
    assert_eq!(
        link.house_panel().model.pending,
        asked,
        "nothing else is sent"
    );
}
