//! Source-shaped quest journal and spell archive over the retained feature owners.
pub mod actions;
pub mod archive;
mod labels;
pub mod model;
pub mod submission;
pub mod tracker;
pub mod widgets;
use super::modal::ModalGuard;
use super::{
    super::{owner::HostOwner, ui::Skins},
    GameModal, open_quests, open_spells,
};
use crate::bevy_shell::ui::sheet;
use bevy::{
    input_focus::{FocusCause, InputFocus},
    prelude::*,
    text::EditableText,
    ui::Checked,
    ui_widgets::Activate,
};
use oteryn_client_ui::cyclopedia_character::{OwnStatisticsRefusal, OwnStatisticsStatus};
use oteryn_client_ui::quest_log::{QUEST_SORT_LABELS, QuestSort};
use oteryn_client_ui_bevy as source;

pub const WAITING_FOR_VOCATION: &str =
    "Waiting for character vocation. Try again after character stats arrive.";
pub const VOCATION_QUEUED: &str = "Vocation lookup queued behind another character request.";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Quests,
    Spells,
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Key {
    pub generation: u64,
    pub tab: Tab,
}
#[derive(Clone, Copy, Component)]
pub struct Action {
    pub key: Key,
    pub kind: Kind,
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Quests,
    Spells,
    Cast,
    Castable,
    LearnedOnly,
    Close,
    ClearTracker,
    CleanTracker,
    HideQuest,
    Pin,
    ShowHidden,
    Completed,
    Refresh,
    Search,
    /// Opens the menu of the list's orders.
    Sort,
    SortBy(QuestSort),
    Track,
    /// Opens the sidebar tracker, or closes it.
    QuestTracker,
    Quest(u32),
    Mission(u32, u32),
    Spell(u32),
    /// The server's number of the vocation; 0 is any, as in the next two.
    Vocation(u8),
    MyVocation,
    Premium(u8),
    Group(u8),
    Assign(usize),
}
#[derive(Clone, Copy, Component, PartialEq, Eq)]
pub enum Field {
    Search,
}
pub type JournalControls = Or<(With<Field>, With<Action>)>;
pub type JournalText = (
    &'static mut Text,
    Has<Detail>,
    Has<Status>,
    Has<QuestTitle>,
    Option<&'static Count>,
    Has<Validation>,
);

#[derive(Component)]
pub struct Overlay;
#[derive(Component)]
pub struct Detail;
#[derive(Component)]
pub struct Status;
#[derive(Component)]
pub struct Validation;

pub enum ValidationError {
    SearchTooLong,
    VocationUnavailable,
    ActorLevelUnavailable,
}

impl ValidationError {
    fn message(&self) -> &'static str {
        match self {
            Self::SearchTooLong => "Search is too long.",
            Self::VocationUnavailable => "Character vocation is unavailable in this session.",
            Self::ActorLevelUnavailable => "Actor level has not been received.",
        }
    }
}

/// The name of the chosen quest over its missions.
#[derive(Component)]
pub struct QuestTitle;
/// A number of quests below the list.
#[derive(Component, Clone, Copy, PartialEq, Eq)]
pub enum Count {
    Completed,
    Hidden,
}
/// What an empty search field says.
#[derive(Component)]
pub struct SearchHint;
/// The mark of a check box.
#[derive(Component)]
pub struct Tick(pub Kind);
#[derive(Component)]
struct FilterCaption(Kind);
type QuestFilters = (bool, oteryn_client_ui::localization::Language);

#[derive(Default)]
pub struct QuestCache {
    pub panel: oteryn_client_ui::quest_log::QuestPanel,
    projection: Option<(QuestFilters, model::Projection)>,
}

#[derive(Resource, Default)]
pub struct State {
    pub displayed_mission: Option<u32>,
    pub displayed_quest: Option<u32>,
    pub key: Option<Key>,
    pub tab: Tab,
    pub widgets: Option<widgets::Widgets>,
    pub selected_spell: Option<u32>,
    pub rows: Vec<model::Row>,
    pub missions: Vec<model::Row>,
    pub validation_error: Option<ValidationError>,
    pub archive: archive::Archive,
    pub hide_completed: bool,
    /// What the check boxes of hidden quests and of the tracker say.
    pub show_hidden: bool,
    pub tracked: bool,
    pub pending: Option<submission::Pending>,
}
pub fn install(app: &mut App) {
    tracker::install(app);
    app.init_resource::<State>()
        .add_systems(Startup, setup.after(super::setup))
        .add_systems(
            Update,
            (keyboard, project, archive::controls, refresh_labels).chain(),
        )
        .add_systems(
            PostUpdate,
            (submission::finish, search_while_typing)
                .chain()
                .after(bevy::text::EditableTextSystems),
        );
}
pub fn setup(mut commands: Commands) {
    commands.spawn((
        Overlay,
        GameModal,
        crate::bevy_shell::ui::window_layout::WindowLayer("journal"),
        GlobalZIndex(155),
        sheet::styled(
            "journal.overlay",
            Node {
                display: Display::None,
                ..default()
            },
        ),
    ));
}
// Bevy injects independent projection, hierarchy and focus owners.
#[allow(clippy::too_many_arguments)]
pub fn project(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    (skin, assets): (Res<Skins>, Res<AssetServer>),
    mut state: ResMut<State>,
    mut quest_cache: Local<QuestCache>,
    mut overlays: Query<(Entity, &mut Node), With<Overlay>>,
    mut text: Query<JournalText>,
    mut focus: ResMut<InputFocus>,
    controls: Query<(), JournalControls>,
    mut lists: Query<&mut super::parts::List>,
) {
    let Some(play) = &owner.play else {
        hide(
            &mut commands,
            &mut state,
            &mut overlays,
            &mut focus,
            &controls,
        );
        return;
    };
    if !play.link.quest_window_open() && !play.link.spellbook_window_open() {
        hide(
            &mut commands,
            &mut state,
            &mut overlays,
            &mut focus,
            &controls,
        );
        return;
    }
    if !owner.input_locked() {
        play.link.refresh_quest_allowance();
    }
    let QuestCache {
        panel: quests,
        projection: cached_quests,
    } = &mut *quest_cache;
    if play.link.update_quest_snapshot(quests) {
        *cached_quests = None;
    }
    let book = play.link.spellbook_state();
    let catalogue = play.link.spell_catalog_panel();
    let q = quests.open;
    let s = book.open || catalogue.open || catalogue.archive_open;
    if !q && !s {
        hide(
            &mut commands,
            &mut state,
            &mut overlays,
            &mut focus,
            &controls,
        );
        return;
    }
    let tab = if q && !s {
        Tab::Quests
    } else if s && !q {
        Tab::Spells
    } else {
        state.tab
    };
    let key = Key {
        generation: owner.generation(),
        tab,
    };
    let Ok((overlay, mut node)) = overlays.single_mut() else {
        return;
    };
    if node.display != Display::Flex {
        node.display = Display::Flex;
    }
    if state.key != Some(key) {
        if let Some(old) = state.widgets.take() {
            commands.entity(old.root).despawn();
        }
        if state.key.is_none_or(|old| old.generation != key.generation) {
            state.hide_completed = false;
        }
        state.key = Some(key);
        state.tab = tab;
        state.selected_spell = None;
        state.rows.clear();
        state.missions.clear();
        state.validation_error = None;
        state.archive = archive::Archive::of(&book);
        let built = if tab == Tab::Spells {
            archive::build(&mut commands, &skin, overlay, key, &book, &catalogue)
        } else {
            widgets::build(&mut commands, &skin, overlay, key, quests)
        };
        if !owner.input_locked() {
            focus.set(built.search, FocusCause::Navigated);
        }
        state.widgets = Some(built);
    }
    let Some(widgets) = state.widgets else {
        return;
    };
    let spells;
    let projection = if tab == Tab::Quests {
        let filters = (
            state.hide_completed,
            oteryn_client_ui::localization::current(),
        );
        if cached_quests
            .as_ref()
            .is_some_and(|(old, _)| *old != filters)
        {
            *cached_quests = None;
        }
        &cached_quests
            .get_or_insert_with(|| (filters, model::quests(quests, filters.0)))
            .1
    } else {
        spells = model::Projection {
            status: archive::project(
                &mut commands,
                (&skin, &assets),
                (&play.link, &book, &catalogue),
                &mut state,
                widgets,
                &mut lists,
            ),
            ..default()
        };
        &spells
    };
    state.show_hidden = quests.show_hidden;
    state.tracked = projection.tracked;
    state.displayed_mission = quests.mission;
    state.displayed_quest = quests.journal_line().map(|line| line.quest_index);
    if state.rows != projection.rows {
        commands.entity(widgets.rows).despawn_children();
        widgets::rows(&mut commands, &skin, widgets.rows, key, &projection.rows);
        state.rows.clone_from(&projection.rows);
    }
    if state.missions != projection.missions {
        commands.entity(widgets.missions).despawn_children();
        widgets::rows(
            &mut commands,
            &skin,
            widgets.missions,
            key,
            &projection.missions,
        );
        state.missions.clone_from(&projection.missions);
    }
    let vocation = if tab == Tab::Spells {
        play.link.own_vocation_status()
    } else {
        OwnStatisticsStatus::Ready
    };
    let vocation_status = match vocation {
        OwnStatisticsStatus::Ready => None,
        OwnStatisticsStatus::Queued => Some(VOCATION_QUEUED),
        OwnStatisticsStatus::Pending => Some(WAITING_FOR_VOCATION),
        OwnStatisticsStatus::Refused { reason, .. } => Some(match reason {
            OwnStatisticsRefusal::Rejected => {
                "The server refused the character statistics request."
            }
            OwnStatisticsRefusal::Expired => "The character statistics request expired.",
            OwnStatisticsRefusal::InvalidVocation => {
                "The server response did not contain a valid character vocation."
            }
        }),
    };
    let validation = state
        .validation_error
        .as_ref()
        .map(ValidationError::message);
    let status_text = vocation_status
        .or(validation)
        .unwrap_or(projection.status.as_str());
    let server_info = play
        .link
        .server_info_feedback(tab == Tab::Spells, state.selected_spell);
    let status_with_info = server_info.map(|message| {
        if status_text.is_empty() {
            message.to_owned()
        } else {
            format!("{status_text}\n{message}")
        }
    });
    let status_text = status_with_info.as_deref().unwrap_or(status_text);
    let validation_text = if vocation_status.is_some() {
        validation.unwrap_or_default()
    } else {
        ""
    };
    for (mut text, detail, status, title, count, validation) in &mut text {
        let number;
        let value = if let Some(count) = count {
            number = match count {
                Count::Completed => projection.completed,
                Count::Hidden => projection.hidden,
            }
            .to_string();
            Some(number.as_str())
        } else if detail {
            Some(projection.detail.as_str())
        } else if title {
            Some(projection.title.as_str())
        } else if status {
            Some(status_text)
        } else if validation {
            Some(validation_text)
        } else {
            None
        };
        if let Some(value) = value
            && text.0 != value
        {
            text.0 = value.into();
        }
    }
}
fn hide(
    commands: &mut Commands,
    state: &mut State,
    overlays: &mut Query<(Entity, &mut Node), With<Overlay>>,
    focus: &mut InputFocus,
    controls: &Query<(), JournalControls>,
) {
    for (_, mut node) in overlays {
        if node.display != Display::None {
            node.display = Display::None;
        }
    }
    if let Some(widgets) = state.widgets.take() {
        if focus.get().is_some_and(|id| controls.contains(id)) {
            focus.clear();
        }
        commands.entity(widgets.root).despawn();
    }
    state.key = None;
    state.rows.clear();
    state.missions.clear();
}
/// The quest list follows every typed letter; the spell pages come from the server and wait
/// for the Search button.
fn search_while_typing(
    fields: Query<(Entity, &Field, &EditableText)>,
    changed: Query<(), (With<Field>, Changed<EditableText>)>,
    mut owner: NonSendMut<HostOwner>,
    mut state: ResMut<State>,
    mut applied: Local<Option<(u64, String)>>,
) {
    let Some(key) = state.key.filter(|key| key.tab == Tab::Quests) else {
        *applied = None;
        return;
    };
    if changed.is_empty() {
        return;
    }
    let Some((_, _, text)) = fields.iter().find(|(_, field, _)| **field == Field::Search) else {
        return;
    };
    let next = (key.generation, text.value().to_string());
    if crate::bevy_shell::pending_text::editing(text) || applied.as_ref() == Some(&next) {
        return;
    }
    let kind = Kind::Search;
    if actions::perform(
        &mut owner,
        &mut state,
        Action { key, kind },
        &actions::values(&fields),
    ) {
        *applied = Some(next);
    }
}
/// The orders of the quest list, below the button that shows the chosen one.
fn sort_menu(
    event: On<Activate>,
    guard: ModalGuard,
    buttons: Query<(&Action, &ComputedNode, &bevy::ui::UiGlobalTransform)>,
    owner: NonSend<HostOwner>,
    skins: Res<Skins>,
    scale: Option<Res<UiScale>>,
    mut commands: Commands,
) {
    let source = event.entity;
    let Ok((action, node, place)) = buttons.get(source) else {
        return;
    };
    if !matches!(action.kind, Kind::Sort) || owner.input_locked() || !guard.allows(source) {
        return;
    }
    let below = (place.translation + Vec2::new(-node.size().x, node.size().y) / 2.)
        * node.inverse_scale_factor()
        * scale.as_ref().map_or(1., |scale| scale.0);
    let key = action.key;
    // The orders of the reference client stand first.
    let orders = [4, 5, 3, 2, 0, 1].map(QuestSort::from_selection);
    let labels = orders.map(|order| labels::caption(QUEST_SORT_LABELS[order.selection()]));
    let entries = super::row_menu::open(
        &mut commands,
        &skins,
        scale.as_deref(),
        below,
        key.generation,
        &labels,
    );
    for (entry, order) in entries.into_iter().zip(orders) {
        commands.entity(entry).observe(
            move |_: On<Activate>,
                  fields: Query<(Entity, &Field, &EditableText)>,
                  mut owner: NonSendMut<HostOwner>,
                  mut state: ResMut<State>| {
                let kind = Kind::SortBy(order);
                submission::request(
                    &mut owner,
                    &mut state,
                    Action { key, kind },
                    &fields,
                    source,
                );
            },
        );
    }
}
pub fn activate(
    event: On<Activate>,
    guard: ModalGuard,
    actions: Query<&Action>,
    fields: Query<(Entity, &Field, &EditableText)>,
    mut owner: NonSendMut<HostOwner>,
    mut state: ResMut<State>,
) {
    if guard.allows(event.entity)
        && let Ok(action) = actions.get(event.entity)
    {
        submission::request(&mut owner, &mut state, *action, &fields, event.entity);
    }
}
pub fn keyboard(
    focus: Res<InputFocus>,
    mut events: MessageReader<bevy::input::keyboard::KeyboardInput>,
    guard: ModalGuard,
    overlays: Query<Entity, With<Overlay>>,
    fields: Query<(Entity, &Field, &EditableText)>,
    mut owner: NonSendMut<HostOwner>,
    mut state: ResMut<State>,
) {
    if owner.input_locked()
        || (!guard.allows_focus(None)
            && !overlays.single().is_ok_and(|overlay| guard.allows(overlay)))
    {
        events.clear();
        return;
    }
    for event in events.read() {
        if event.state != bevy::input::ButtonState::Pressed || event.repeat {
            continue;
        }
        let Some(key) = state.key else {
            continue;
        };
        let kind = match event.key_code {
            KeyCode::Escape => Kind::Close,
            KeyCode::Enter | KeyCode::NumpadEnter
                if focus.get().is_some_and(|id| fields.get(id).is_ok()) =>
            {
                Kind::Search
            }
            _ => continue,
        };
        submission::request(
            &mut owner,
            &mut state,
            Action { key, kind },
            &fields,
            focus
                .get()
                .or_else(|| overlays.iter().next())
                .unwrap_or(Entity::PLACEHOLDER),
        );
    }
}
fn refresh_labels(
    owner: NonSend<HostOwner>,
    state: Res<State>,
    skins: Res<Skins>,
    mut labels: Query<(&FilterCaption, &mut Text)>,
    mut ticks: Query<(&Tick, &mut ImageNode)>,
    fields: Query<(&Field, &EditableText)>,
    mut hints: Query<&mut Node, With<SearchHint>>,
) {
    if labels.is_empty() {
        return;
    }
    for (tick, mut image) in &mut ticks {
        let on = match tick.0 {
            Kind::Completed => !state.hide_completed,
            Kind::ShowHidden => state.show_hidden,
            Kind::Track => state.tracked,
            _ => continue,
        };
        let wanted = if on { &skins.checked } else { &skins.unchecked };
        if image.image != *wanted {
            image.image = wanted.clone();
        }
    }
    let empty = (fields.iter()).all(|(_, field)| field.value().to_string().is_empty());
    let display = if empty { Display::Flex } else { Display::None };
    for mut hint in &mut hints {
        if hint.display != display {
            hint.display = display;
        }
    }
    let Some(play) = &owner.play else {
        return;
    };
    let sort = play.link.quest_sort_selection();
    for (label, mut text) in &mut labels {
        if !matches!(label.0, Kind::Sort) {
            continue;
        }
        let caption = labels::caption(QUEST_SORT_LABELS[sort]);
        if text.0 != caption {
            text.0 = caption.to_owned();
        }
    }
}
