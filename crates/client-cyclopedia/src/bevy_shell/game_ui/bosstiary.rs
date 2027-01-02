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
        widgets::{GREY, RED, column, framed, heading, label, node, paragraph, row, show_notice},
    },
    cyclopedia_frame::known_gold,
    modal::ModalGuard,
    otui,
    parts::{self, Cells, FillCell, HoverText, List, ListSpec, Picture, SearchSpec},
};
use bevy::{
    input_focus::{FocusCause, InputFocus},
    prelude::*,
    ui::InteractionDisabled,
    ui_widgets::{Activate, ValueChange},
};
use oteryn_client_ui::boss_encounter::{BossEncounterPanel, Intent};
use oteryn_client_ui_bevy as source;
use std::collections::VecDeque;

pub mod actions;
pub mod controls;
pub mod encounter;
pub mod frame;
pub mod gallery;
pub mod model;
pub mod slots;

use actions::{Removal, Waiting, activate, order};
pub(super) use controls::WindowAccess;
use controls::{BossFind, BossList, SLOT_LISTS};
pub(super) use controls::{bind_tab, show_tab};
use frame::Page;
use model::{Boss, Model, Row};

/// The scroll area of a page.
#[derive(Component)]
pub struct Window;
/// The whole window.
#[derive(Component)]
pub struct Shell;
#[derive(Component)]
pub struct TabButton(pub u64, pub BossTab);

#[derive(Component, Clone, Copy)]
pub struct Action {
    pub generation: u64,
    pub kind: Kind,
}
/// What a button of the window does; a slot counts from zero.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Request(Intent),
    /// Chooses this hazard level.
    Hazard(u8),
    Difficulty,
    Page {
        forward: bool,
    },
    Select(usize),
    Remove(usize),
}

/// The "Track" box of one boss, by the server's boss key.
#[derive(Component, Clone)]
pub struct TrackToggle {
    pub generation: u64,
    pub key: String,
}
/// The Bosstiary tracker as the cards show it: tracked boss keys, and whether the tracker can
/// take a change now.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Tracking {
    pub keys: Vec<String>,
    pub ready: bool,
    feedback: Option<&'static str>,
}

/// What the player chose in the window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct View {
    pub page: usize,
    /// A boss from a tracker: its page stays open until the player turns it.
    follow: Option<String>,
    pub search: String,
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
pub struct State {
    pub generation: u64,
    root: Option<Entity>,
    pub page: Option<Page>,
    pub view: View,
    pub model: Option<Model>,
    /// The line of refusals above the bottom bar.
    notice: String,
    /// The bosses in the three lists and the selected one.
    pub rows: [(Vec<Row>, Option<usize>); 3],
    /// The orders that wait for the replies before them, in the player's order.
    waiting: VecDeque<Waiting>,
    /// The order that is being answered.
    pub sent: Option<actions::Order>,
    removal: Option<Removal>,
    question: Option<Entity>,
    /// The cursor asked for last: a refused read is not repeated.
    asked_next: Option<u32>,
    /// The session whose restored window already asked for its catalogue.
    asked: Option<u64>,
    /// Whether the boss list and the slots were there: a boss room takes them away.
    loaded: bool,
    slots_loaded: bool,
    /// The boss of the Encounter page, which outlives the list.
    chosen: Option<String>,
}

pub fn install(app: &mut App) {
    app.init_resource::<State>().add_systems(Update, project);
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
) {
    let generation = owner.generation();
    let play = owner.play.as_ref().filter(|_| {
        owner.phase == Phase::Playing && owner.settings.preferences.panel_visible("bosstiary")
    });
    // A closed window or a new session starts anew and withdraws an open question.
    if state.root.is_some() && (play.is_none() || state.generation != generation) {
        if let Some(root) = state.root {
            if let Some(focus) = focus.as_mut() {
                clear_focus(focus, root, &parents);
            }
            commands.entity(root).try_despawn();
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
    let mut panel = play.link.boss_encounter_panel();
    if let Some(boss) = actions::picked(state) {
        panel.fields[0] = boss;
    }
    if let Some(boss) = play.link.boss_focus_take() {
        // The page is drawn again, with the search and the filters that show the boss.
        state.view = View {
            follow: Some(boss),
            finds: std::mem::take(&mut state.view.finds),
            picks: std::mem::take(&mut state.view.picks),
            ..default()
        };
        if let Some(page) = state.page.take_if(|page| page.tab == BossTab::Catalogue) {
            if let Some(focus) = focus.as_mut() {
                clear_focus(focus, page.panel, &parents);
            }
            commands.entity(page.panel).try_despawn();
        }
    }
    let tracking = tracking(play);
    let root = *(state.root).get_or_insert_with(|| frame::spawn(&mut commands));
    let rows = model::rows(&panel, &state.view);
    let mut model = model::model(&panel, &state.view, &tracking, (tab, known_gold(play)));
    if model == Model::Slots(None) && !actions::reading_slots(&owner, state, &panel) {
        model = Model::NoSlots;
    }
    if state.page.as_ref().is_none_or(|page| page.tab != tab) {
        if let Some(old) = state.page.take() {
            if let Some(focus) = focus.as_mut() {
                clear_focus(focus, old.panel, &parents);
            }
            commands.entity(old.panel).try_despawn();
        }
        state.page = Some(frame::page(
            &mut commands,
            &skins,
            root,
            (generation, tab),
            &state.view,
            &rows[SLOT_LISTS],
            play.link.boss_difficulty_panel().selected,
        ));
        state.model = None;
        state.notice.clear();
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
            Model::NoSlots => slots::refused(&mut commands, &skins, page.main, generation),
            Model::Encounter { text, unlocked } => {
                paragraph(&mut commands, &skins, page.main, text.as_str());
                encounter::levels(&mut commands, &skins, page.main, generation, *unlocked);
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
        show_notice(&mut commands, page.notice, notice.clone());
        state.notice = notice;
    }
    actions::question(&mut commands, &skins, state, &panel, tab, root);
}

/// The icon that opens the Encounter tab.
#[cfg(any(test, feature = "test-support"))]
pub fn encounter_icon(app: &mut App) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &TabButton)>()
        .iter(world)
        .find_map(|(entity, tab)| (tab.1 == BossTab::Encounter).then_some(entity))
}
