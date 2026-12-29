//! The Bosstiary, Boss Slots and Encounter pages of the Cyclopedia over the capability-117 owner,
//! after OTClient's game_cyclopedia/tab/bosstiary and tab/boss_slots.
use super::{
    super::{
        gameplay_dialogs::popup::context_caption as caption,
        owner::{ActivePlay, BossTab, HostOwner, Phase},
        ui::Skins,
    },
    bestiary::{
        bars::kill_bars,
        clear_focus,
        model::{shorten, thousands},
        widgets::{GREY, column, framed, heading, label, node, paragraph, row},
    },
    modal::ModalGuard,
    otui,
    parts::{self, Cells, FillCell, HoverText, List, ListSpec, Picture, SearchSpec},
};
use bevy::{
    input_focus::{FocusCause, InputFocus},
    prelude::*,
    text::EditableText,
    ui::InteractionDisabled,
    ui_widgets::{Activate, ValueChange},
};
use oteryn_client_ui::boss_encounter::{BossEncounterPanel, Intent};
use oteryn_client_ui_bevy as source;

mod actions;
mod controls;
mod encounter;
mod frame;
mod gallery;
mod model;
mod slots;

use actions::{Removal, Waiting, activate, order};
pub(super) use controls::bind_tab;
use controls::{BossFind, BossList, SLOT_LISTS, WindowAccess, close};
use frame::{Frame, Page};
use model::{Boss, Model, Row};

/// The scroll area of a page.
#[derive(Component)]
struct Window;
/// The whole window.
#[derive(Component)]
struct Shell;
#[derive(Component)]
struct Close(u64);
#[derive(Component)]
struct TabButton(u64, BossTab);

#[derive(Component, Clone, Copy)]
struct Action {
    generation: u64,
    kind: Kind,
}
/// What a button of the window does; a slot counts from zero.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Request(Intent),
    Difficulty,
    Page { forward: bool },
    Select(usize),
    Remove(usize),
}

/// The "Track" box of one boss, by the server's boss key.
#[derive(Component, Clone)]
struct TrackToggle {
    generation: u64,
    key: String,
}
/// The Bosstiary tracker as the cards show it: tracked boss keys, and whether the tracker can
/// take a change now.
#[derive(Clone, Default, PartialEq, Eq)]
struct Tracking {
    keys: Vec<String>,
    ready: bool,
    feedback: Option<&'static str>,
}

/// What the player chose in the window.
#[derive(Clone, Debug, PartialEq, Eq)]
struct View {
    page: usize,
    /// A boss from a tracker: its page stays open until the player turns it.
    follow: Option<String>,
    search: String,
    /// Bane, Archfoe and Nemesis; shown while checked.
    types: [bool; 3],
    /// No kills, few kills, Prowess, Expertise and Mastery.
    stages: [bool; 5],
    /// The typed texts of the three boss lists.
    finds: [String; 3],
    /// The boss picked for each slot.
    picks: [Option<String>; 2],
}
impl Default for View {
    fn default() -> Self {
        Self {
            page: 0,
            follow: None,
            search: String::new(),
            types: [true; 3],
            stages: [true; 5],
            finds: Default::default(),
            picks: [None, None],
        }
    }
}

#[derive(Resource, Default)]
struct State {
    generation: u64,
    frame: Option<Frame>,
    page: Option<Page>,
    view: View,
    model: Option<Model>,
    /// The line of refusals above the bottom bar.
    notice: String,
    /// The bosses in the three lists and the selected one.
    rows: [(Vec<Row>, Option<usize>); 3],
    /// An order that waits for the reply before it.
    waiting: Option<Waiting>,
    removal: Option<Removal>,
    question: Option<Entity>,
    /// The cursor asked for last: a refused read is not repeated.
    asked_next: Option<u32>,
    /// The session whose restored window already asked for its catalogue.
    asked: Option<u64>,
}

pub(super) fn install(app: &mut App) {
    app.init_resource::<State>()
        .add_systems(Update, project)
        .add_systems(PostUpdate, super::cyclopedia_navigation::strip_feedback);
}

fn tracking(play: &ActivePlay) -> Tracking {
    let tracker = play.link.cyclopedia_tracker_panel();
    Tracking {
        keys: (tracker.bosstiary_snapshot.iter())
            .flat_map(|tracked| &tracked.entries)
            .map(|entry| entry.creature_key.clone())
            .collect(),
        ready: tracker.selected && !tracker.tracker_busy(true),
        feedback: tracker.widget_feedback[1],
    }
}

/// The fields, lists and buttons that change in place.
#[derive(bevy::ecs::system::SystemParam)]
struct Controls<'w, 's> {
    finds: Query<'w, 's, &'static BossFind>,
    lists: Query<'w, 's, (&'static BossList, &'static mut List)>,
    buttons: Query<'w, 's, (Entity, &'static Action, Has<InteractionDisabled>)>,
}

#[allow(clippy::too_many_arguments)] // Projection owns the retained window, its controls and focus.
fn project(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    skins: Res<Skins>,
    mut state: ResMut<State>,
    mut focus: Option<ResMut<InputFocus>>,
    parents: Query<&ChildOf>,
    mut controls: Controls,
    assets: Option<Res<AssetServer>>,
    art: Option<Res<crate::bevy_shell::ui::OptionalArt>>,
) {
    let generation = owner.generation();
    let play = owner.play.as_ref().filter(|_| {
        owner.phase == Phase::Playing && owner.settings.preferences.panel_visible("bosstiary")
    });
    // A closed window or a new session starts anew and withdraws an open question.
    if state.frame.is_some() && (play.is_none() || state.generation != generation) {
        if let Some(frame) = &state.frame {
            if let Some(focus) = focus.as_mut() {
                clear_focus(focus, frame.root, &parents);
            }
            commands.entity(frame.root).try_despawn();
        }
        *state = State {
            asked: state.asked,
            ..default()
        };
    }
    let Some(play) = play else {
        return;
    };
    let state = &mut *state;
    state.generation = generation;
    let tab = owner.boss_tab;
    let turned = state.page.as_ref().is_none_or(|page| page.tab != tab);
    actions::advance(play, state, &owner, turned && tab == BossTab::Slots);
    let panel = play.link.boss_encounter_panel();
    if let Some(boss) = play.link.boss_focus_take() {
        // The page is drawn again, with the search and the filters that show the boss.
        state.view = View {
            follow: Some(boss),
            finds: std::mem::take(&mut state.view.finds),
            picks: std::mem::take(&mut state.view.picks),
            ..default()
        };
        if let Some(page) = state.page.take_if(|page| page.tab == BossTab::Catalogue) {
            commands.entity(page.body).try_despawn();
            commands.entity(page.bottom).try_despawn();
        }
    }
    let tracking = tracking(play);
    let frame = match &state.frame {
        Some(frame) => *frame,
        None => frame::spawn(
            &mut commands,
            &skins,
            generation,
            (assets.as_deref()).and_then(|a| super::viewport::sidebar_texture(a, art.as_deref())),
        ),
    };
    state.frame = Some(frame);
    let rows = model::rows(&panel, &state.view);
    let model = model::model(&panel, &state.view, &tracking, tab);
    if state.page.as_ref().is_none_or(|page| page.tab != tab) {
        if let Some(old) = state.page.take() {
            if let Some(focus) = focus.as_mut() {
                clear_focus(focus, old.body, &parents);
                clear_focus(focus, old.bottom, &parents);
            }
            commands.entity(old.body).try_despawn();
            commands.entity(old.bottom).try_despawn();
        }
        frame::strip(&mut commands, &skins, frame, generation, tab);
        state.page = Some(frame::page(
            &mut commands,
            &skins,
            frame,
            (generation, tab),
            &state.view,
            &rows[SLOT_LISTS],
            play.link.boss_difficulty_panel().selected,
        ));
        state.model = None;
    } else {
        for (list, mut shown) in &mut controls.lists {
            if state.rows[list.0] != rows[list.0] || shown.selected() != rows[list.0].1 {
                shown.show(rows[list.0].0.len(), rows[list.0].1);
            }
        }
    }
    let Some(page) = state.page else {
        return;
    };
    if state.model.as_ref() != Some(&model) {
        // A search that is being typed goes on in the field that takes its place.
        let typing = (focus.as_ref().and_then(|focus| focus.get()))
            .and_then(|id| controls.finds.get(id).ok())
            .map(|find| find.0)
            .filter(|find| *find < SLOT_LISTS);
        for area in [page.main, page.pager] {
            if let Some(focus) = focus.as_mut() {
                clear_focus(focus, area, &parents);
            }
            commands.entity(area).despawn_children();
        }
        match &model {
            Model::Gallery(gallery) => {
                gallery::cards(&mut commands, &skins, page, generation, gallery);
            }
            Model::Slots(slots) => {
                let fields = slots::page(
                    &mut commands,
                    &skins,
                    page.main,
                    generation,
                    slots.as_deref(),
                    (&state.view, &rows),
                );
                if let Some(field) = typing.and_then(|slot| fields[slot])
                    && let Some(focus) = focus.as_mut()
                {
                    focus.set(field, FocusCause::Navigated);
                }
            }
            Model::Encounter(encounter) => {
                paragraph(&mut commands, &skins, page.main, encounter.as_str());
            }
        }
        state.model = Some(model);
    }
    state.rows = rows;
    for (entity, action, disabled) in &controls.buttons {
        if let Kind::Select(slot) = action.kind {
            let ready = state.rows[slot].1.is_some();
            if ready && disabled {
                commands.entity(entity).try_remove::<InteractionDisabled>();
            } else if !ready && !disabled {
                commands.entity(entity).try_insert(InteractionDisabled);
            }
        }
    }
    let notice = model::notice(&panel, &tracking, tab);
    if state.notice != notice {
        commands
            .entity(frame.notice)
            .try_insert(Text::new(notice.clone()));
        state.notice = notice;
    }
    actions::question(&mut commands, &skins, state, &panel, tab, frame.root);
}

#[cfg(test)]
mod tests;
#[cfg(test)]
pub(super) fn open_encounter_tab(app: &mut App) -> Result<(), Box<dyn std::error::Error>> {
    tests::tab(app, BossTab::Encounter)
}
/// Picks a boss of the Encounter page's list.
#[cfg(test)]
pub(super) fn pick_boss(app: &mut App, name: &str) -> Result<(), Box<dyn std::error::Error>> {
    tests::pick(app, SLOT_LISTS, name)
}

/// The icon that opens the Encounter tab.
#[cfg(test)]
pub(super) fn encounter_icon(app: &mut App) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &TabButton)>()
        .iter(world)
        .find_map(|(entity, tab)| (tab.1 == BossTab::Encounter).then_some(entity))
}
