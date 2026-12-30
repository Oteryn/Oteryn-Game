//! Source-shaped quest journal and spell archive over the retained feature owners.
mod actions;
mod archive;
mod labels;
mod model;
mod submission;
mod tracker;
mod widgets;
use super::modal::ModalGuard;
use super::{
    super::{owner::HostOwner, ui::Skins},
    GameModal,
};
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

const WAITING_FOR_VOCATION: &str =
    "Waiting for character vocation. Try again after character stats arrive.";
const VOCATION_QUEUED: &str = "Vocation lookup queued behind another character request.";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Tab {
    #[default]
    Quests,
    Spells,
}
#[derive(Clone, Copy, PartialEq, Eq)]
struct Key {
    generation: u64,
    tab: Tab,
}
#[derive(Clone, Copy, Component)]
struct Action {
    key: Key,
    kind: Kind,
}
#[derive(Clone, Copy)]
enum Kind {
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
enum Field {
    Search,
}
type JournalControls = Or<(With<Field>, With<Action>)>;
type JournalText = (
    &'static mut Text,
    Has<Detail>,
    Has<Status>,
    Has<Tracker>,
    Has<Validation>,
);

#[derive(Component)]
struct Overlay;
#[derive(Component)]
struct Detail;
#[derive(Component)]
struct Status;
#[derive(Component)]
struct Validation;

enum ValidationError {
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

#[derive(Component)]
struct Tracker;
#[derive(Component)]
struct FilterCaption(Kind);
type QuestFilters = (bool, oteryn_client_ui::localization::Language);

#[derive(Default)]
struct QuestCache {
    panel: oteryn_client_ui::quest_log::QuestPanel,
    projection: Option<(QuestFilters, model::Projection)>,
}

#[derive(Resource, Default)]
struct State {
    displayed_mission: Option<u32>,
    displayed_quest: Option<u32>,
    key: Option<Key>,
    tab: Tab,
    widgets: Option<widgets::Widgets>,
    selected_spell: Option<u32>,
    rows: Vec<model::Row>,
    missions: Vec<model::Row>,
    validation_error: Option<ValidationError>,
    archive: archive::Archive,
    hide_completed: bool,
    pending: Option<submission::Pending>,
}
pub(super) fn open_quests(owner: &mut HostOwner) {
    if owner.modal_active() {
        return;
    }
    if let Some(play) = &owner.play {
        play.link.spellbook_set_open(false);
        play.link.open_quest_log(false);
    }
}
pub(super) fn open_spells(owner: &mut HostOwner) {
    if owner.modal_active() {
        return;
    }
    if let Some(play) = &owner.play {
        play.link.quest_set_open(false);
        play.link.spell_catalog_open();
    }
}
pub(super) fn install(app: &mut App) {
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
fn setup(mut commands: Commands) {
    commands.spawn((
        Overlay,
        GameModal,
        crate::bevy_shell::ui::window_layout::WindowLayer("journal"),
        GlobalZIndex(155),
        Node {
            position_type: PositionType::Absolute,
            width: percent(100.),
            height: percent(100.),
            display: Display::None,
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            ..default()
        },
    ));
}
// Bevy injects independent projection, hierarchy and focus owners.
#[allow(clippy::too_many_arguments)]
fn project(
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
    if !owner.modal_active() {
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
        if !owner.modal_active() {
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
    for (mut text, detail, status, tracker, validation) in &mut text {
        let value = if detail {
            Some(projection.detail.as_str())
        } else if tracker {
            Some(projection.tracker.as_str())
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
    if !matches!(action.kind, Kind::Sort) || owner.modal_active() || !guard.allows(source) {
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
fn activate(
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
fn keyboard(
    focus: Res<InputFocus>,
    mut events: MessageReader<bevy::input::keyboard::KeyboardInput>,
    guard: ModalGuard,
    overlays: Query<Entity, With<Overlay>>,
    fields: Query<(Entity, &Field, &EditableText)>,
    mut owner: NonSendMut<HostOwner>,
    mut state: ResMut<State>,
) {
    if owner.modal_active()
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
    mut labels: Query<(&FilterCaption, &mut Text)>,
) {
    if labels.is_empty() {
        return;
    }
    let Some(play) = &owner.play else {
        return;
    };
    let sort = play.link.quest_sort_selection();
    for (label, mut text) in &mut labels {
        let value: String = match label.0 {
            Kind::Completed => if state.hide_completed {
                "Show completed: off"
            } else {
                "Show completed: on"
            }
            .into(),
            Kind::Sort => labels::caption(QUEST_SORT_LABELS[sort]).into(),
            _ => continue,
        };
        let caption = labels::caption(&value);
        if text.0 != caption {
            text.0 = caption.to_owned();
        }
    }
}
#[cfg(test)]
mod tests;

#[cfg(test)]
mod input_tests;

#[cfg(test)]
#[path = "journal/server_info_tests.rs"]
mod server_info_tests;
