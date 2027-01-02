//! The Bestiary and Charms pages of the Cyclopedia over the capability-67 owner, after OTClient's
//! game_cyclopedia/tab/bestiary and tab/charms.
pub mod bars;
pub mod charm_page;
pub mod detail;
mod loading;
pub mod model;
pub mod pages;
pub mod widgets;
use super::{
    super::{
        gameplay_dialogs::popup::context_caption as localized,
        owner::{ActivePlay, HostOwner, Phase},
        ui::Skins,
    },
    cyclopedia_frame::known_gold,
    modal::ModalGuard,
    parts::{self, HoverText, List, Picture},
};
use bevy::{
    input_focus::InputFocus,
    prelude::*,
    text::EditableText,
    ui::InteractionDisabled,
    ui_widgets::{Activate, ValueChange},
};
use loading::Loads;
use oteryn_client_ui::{
    charm_progression::{Intent, Panel},
    quick_loot,
};
use oteryn_client_ui_bevy as source;

/// What a control does when the player uses it.
#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct Does(pub Act);
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Act {
    Close,
    Back,
    Page { forward: bool },
    Find,
    Category(String),
    Creature(u16),
    Track { checked: bool },
    Loot(quick_loot::Action),
    Kind { minor: bool },
    Charm(u32),
    Ask(Question),
}
/// The charm actions that OTClient asks about first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Question {
    Unlock,
    Assign,
    Clear,
    ResetAll,
}
/// The action a question is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Order {
    question: Question,
    pub charm: u32,
    creature: Option<u16>,
}

/// Where the player is in the Bestiary.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Stage {
    #[default]
    Categories,
    Category(String),
    Search {
        text: String,
        /// A creature another window asked for by its full name.
        exact: bool,
    },
    Creature(u16),
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct View {
    pub stage: Stage,
    /// Where "Back" leads from a creature.
    before: Stage,
    pub page: usize,
    /// A search that opens its creature once the list says it is the only one.
    pub single: bool,
    pub minor: bool,
    pub charm: Option<u32>,
    /// The typed part of the name of a charm's creature, and the creature picked there.
    pub filter: String,
    creature: Option<u16>,
}
impl View {
    pub fn go(&mut self, stage: Stage) {
        self.stage = stage;
        self.page = 0;
        self.single = false;
    }
    fn open_creature(&mut self, race: u16) {
        let before = std::mem::take(&mut self.stage);
        self.go(Stage::Creature(race));
        self.before = before;
    }
}
/// Everything a page is drawn from.
#[derive(Clone, PartialEq)]
struct Seen {
    panel: Panel,
    view: View,
    tracking: Option<Tracking>,
    loot: String,
    /// The refusal of an automatic read.
    refused: String,
    level: Option<u32>,
    /// The gold the charm prices are compared with.
    gold: Option<u64>,
    /// How many Animus Masteries the character has, once their window told it.
    masteries: Option<u16>,
}
#[derive(Resource, Default)]
pub struct State {
    pub generation: u64,
    shell: Option<widgets::Shell>,
    pub charms: bool,
    loads: Loads,
    pub view: View,
    seen: Option<Seen>,
    model: Option<model::Model>,
    /// The creatures in the list of the Charms page.
    targets: Vec<(u16, String)>,
    pub asked: Option<Order>,
    due: Option<Order>,
    /// The open loot list menu; the entity is gone once the player chose.
    menu: Option<Entity>,
    /// The search was sent; its field becomes empty.
    searched: bool,
}
impl State {
    fn stop(&mut self) {
        *self = Self::default();
    }
}
/// The field that searches creatures, and the one that searches a charm's creatures.
#[derive(Component)]
pub struct CreatureSearch;
#[derive(Component)]
pub struct TargetSearch;
#[derive(Component)]
pub struct TargetList;
/// The button beside the creature search; it needs a text.
#[derive(Component)]
struct FindButton;
/// A loot picture that offers its loot list menu.
#[derive(Component)]
pub struct LootTile(pub u32);

/// The gold the server charges for a Remove or ResetAll: removal is the level times 100 gold
/// (75 with the Charm Expansion, `charm_state::removal_fee_gold`); a reset is 100,000 gold plus
/// 11,000 per level above 100, a quarter less with the Expansion (`charm::reset_all_fee`).
/// The reply reports the Expansion as no assignment slot limit.
fn fee(intent: Intent, level: u32, expansion: bool) -> Option<u64> {
    let level = u64::from(level);
    match intent {
        Intent::Remove => level.checked_mul(if expansion { 75 } else { 100 }),
        Intent::ResetAll => {
            let fee = level
                .saturating_sub(100)
                .checked_mul(11_000)?
                .checked_add(100_000)?;
            if expansion {
                fee.checked_mul(75).map(|n| n / 100)
            } else {
                Some(fee)
            }
        }
        Intent::Query | Intent::Unlock | Intent::Assign => None,
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tracking {
    checked: bool,
    busy: bool,
}

/// The tracker key of the creature in the open page: only a creature whose kills count.
fn tracking_key(panel: &Panel, race: u16) -> Option<&str> {
    let detail = (panel.catalogue.detail_card.as_ref()).filter(|card| card.race == race)?;
    let progress = model::progress_of(panel, race)?;
    if progress.kill_count == 0 || progress.is_complete() {
        return None;
    }
    detail.tracker_key.as_deref()
}

pub fn tracking(play: &ActivePlay, panel: &Panel, view: &View) -> Option<Tracking> {
    let Stage::Creature(race) = view.stage else {
        return None;
    };
    let key = tracking_key(panel, race)?;
    let tracker = play.link.cyclopedia_tracker_panel();
    let snapshot = tracker.bestiary_snapshot.as_ref()?;
    tracker.selected.then(|| Tracking {
        checked: snapshot
            .entries
            .iter()
            .any(|entry| entry.creature_key == key),
        busy: tracker.tracker_busy(false),
    })
}

fn level(play: &ActivePlay) -> Option<u32> {
    play.link
        .skill_progress_panel()
        .complete
        .map(|complete| complete.level)
}

pub fn install(app: &mut App) {
    app.init_resource::<State>()
        .add_message::<bevy::input::keyboard::KeyboardInput>()
        .add_systems(Update, (keyboard, project).chain());
}

/// The text fields of the pages; each query excludes the other's entity.
#[derive(bevy::ecs::system::SystemParam)]
struct Fields<'w, 's> {
    creature: Query<'w, 's, &'static mut EditableText, With<CreatureSearch>>,
    target: Query<'w, 's, Entity, With<TargetSearch>>,
    lists: Query<'w, 's, &'static mut List, With<TargetList>>,
}

#[allow(clippy::too_many_arguments)] // Projection owns the retained page, its fields and focus.
fn project(
    mut commands: Commands,
    page: Option<Res<super::cyclopedia_navigation::CharmPage>>,
    owner: NonSend<HostOwner>,
    skins: Res<Skins>,
    mut state: ResMut<State>,
    mut focus: ResMut<InputFocus>,
    parents: Query<&ChildOf>,
    mut fields: Fields,
) {
    let play = owner
        .play
        .as_ref()
        .filter(|_| owner.phase == Phase::Playing)
        .filter(|play| play.link.charm_progression_panel().open);
    if state.generation != owner.generation() || play.is_none() {
        if let Some(shell) = &state.shell {
            clear_focus(&mut focus, shell.root, &parents);
            commands.entity(shell.root).try_despawn();
        }
        // An untouched state stays unchanged.
        if state.shell.is_some() || state.generation != owner.generation() {
            state.stop();
            state.generation = owner.generation();
        }
    }
    let Some(play) = play else {
        return;
    };
    let charms = page.is_some_and(|page| page.0);
    if state.shell.is_some() && state.charms != charms {
        if let Some(shell) = state.shell.take() {
            clear_focus(&mut focus, shell.root, &parents);
            commands.entity(shell.root).try_despawn();
        }
        // Each page starts anew, as `showBestiary` and `showCharms` do.
        state.view = View::default();
        state.seen = None;
        state.model = None;
        state.targets.clear();
        state.asked = None;
    }
    state.charms = charms;
    loading::run(play, &mut state);
    if std::mem::take(&mut state.searched) {
        for mut field in &mut fields.creature {
            *field = widgets::search_text("");
        }
    }
    let panel = play.link.charm_progression_panel();
    let seen = Seen {
        tracking: tracking(play, &panel, &state.view),
        loot: match state.view.stage {
            Stage::Creature(_) => play.link.discovery_panel().loot.feedback,
            _ => String::new(),
        },
        refused: state.loads.refused.clone(),
        level: level(play).filter(|_| charms),
        gold: charms.then(|| known_gold(play)).flatten(),
        masteries: Some(play.link.animus_panel())
            .filter(|animus| animus.loaded)
            .map(|animus| animus.total),
        view: state.view.clone(),
        panel,
    };
    if state.shell.is_some() && state.seen.as_ref() == Some(&seen) {
        return;
    }
    let shell = match &state.shell {
        Some(shell) => *shell,
        None => widgets::shell(&mut commands, &skins, state.generation, charms),
    };
    state.shell = Some(shell);
    let model = if charms {
        model::Model::Charms(Box::new(model::charms(
            &seen.panel,
            &seen.view,
            (seen.level, seen.gold),
        )))
    } else if let Stage::Creature(race) = seen.view.stage {
        let mut detail = model::detail(&seen.panel, race, seen.tracking, seen.masteries);
        for item in detail.loot.iter_mut().flatten().flatten() {
            item.mark = (item.definition)
                .and_then(|id| super::cyclopedia_items::worth(&play.link, id))
                .and_then(super::cyclopedia_items::worth_mark);
        }
        model::Model::Detail(Box::new(detail))
    } else {
        model::Model::Grid(model::grid(&seen.panel, &seen.view, seen.masteries))
    };
    let chosen = match &model {
        model::Model::Charms(charms) => charms.chosen.as_ref().map(|chosen| chosen.id),
        _ => None,
    };
    let targets = model::targets(&seen.panel, chosen, &seen.view.filter);
    let picked = (seen.view.creature)
        .and_then(|picked| targets.iter().position(|(race, _)| *race == picked));
    if state.model.as_ref() != Some(&model) {
        let typing = (fields.target.iter()).any(|field| focus.get() == Some(field));
        clear_focus(&mut focus, shell.body, &parents);
        clear_focus(&mut focus, shell.pager, &parents);
        commands.entity(shell.body).despawn_children();
        commands.entity(shell.pager).despawn_children();
        let field = widgets::page(
            &mut commands,
            &skins,
            shell,
            &model,
            (&seen.view, targets.len(), picked),
        );
        if typing && let Some(field) = field {
            focus.set(field, bevy::input_focus::FocusCause::Navigated);
        }
        state.model = Some(model);
    } else if state.targets != targets {
        for mut list in &mut fields.lists {
            list.show(targets.len(), picked);
        }
    }
    state.targets = targets;
    let notice = notice(&seen);
    widgets::show_notice(&mut commands, shell.notice, notice);
    state.seen = Some(seen);
}

/// The answer the player waits for or a refusal; that the pages were read is no news.
fn notice(seen: &Seen) -> String {
    let panel = &seen.panel;
    if !panel.selected {
        return localized(
            "Bestiary unavailable in this session",
            "Bestiariusz jest niedostępny w tej sesji",
        )
        .into();
    }
    if let Some(feedback) = panel.capture_feedback {
        return feedback.into();
    }
    if !panel.pending && !routine(panel) {
        return panel.feedback.clone();
    }
    if !seen.refused.is_empty() {
        return seen.refused.clone();
    }
    seen.loot.clone()
}

/// Whether the feedback says nothing the player has to read.
fn routine(panel: &Panel) -> bool {
    panel.feedback.is_empty()
        || panel.feedback == tr!("Bestiary progress refreshed.")
        || panel.feedback == "Charm names and descriptions updated"
}

fn perform(
    owner: &HostOwner,
    state: &mut State,
    skins: &Skins,
    commands: &mut Commands,
    act: Act,
    typed: Option<String>,
) {
    let (Some(play), Some(shell)) = (&owner.play, state.shell) else {
        return;
    };
    if owner.phase != Phase::Playing
        || owner.input_locked()
        || owner.generation() != state.generation
    {
        return;
    }
    if act == Act::Close {
        play.link.bestiary_close();
        return;
    }
    if play.view.gameplay_input_blocked(&play.link) {
        return;
    }
    state.loads.again(&play.link.charm_progression_panel());
    match act {
        Act::Close => {}
        Act::Back => {
            let stage = match state.view.stage {
                Stage::Creature(_) => std::mem::take(&mut state.view.before),
                _ => Stage::Categories,
            };
            state.view.go(stage);
        }
        Act::Page { forward } => {
            let page = match &state.model {
                Some(model::Model::Grid(grid)) if forward => (grid.page + 1).min(grid.pages - 1),
                Some(model::Model::Grid(grid)) => grid.page.saturating_sub(1),
                _ => return,
            };
            state.view.page = page;
        }
        Act::Find => {
            if let Some(text) = typed.filter(|text| !text.is_empty()) {
                state.view.go(Stage::Search { text, exact: false });
                state.view.single = true;
                state.searched = true;
            }
        }
        Act::Category(name) => state.view.go(Stage::Category(name)),
        Act::Creature(race) => state.view.open_creature(race),
        Act::Track { checked } => {
            let Stage::Creature(race) = state.view.stage else {
                return;
            };
            let panel = play.link.charm_progression_panel();
            if let (Some(key), Some(tracking)) = (
                tracking_key(&panel, race),
                tracking(play, &panel, &state.view),
            ) && !tracking.busy
                && tracking.checked != checked
            {
                use oteryn_client_ui::cyclopedia_tracker::Intent;
                let intent = if checked { Intent::Add } else { Intent::Remove };
                play.link.cyclopedia_tracker_change(false, intent, key);
            }
        }
        Act::Loot(action) => {
            play.link.quick_loot_action(action);
        }
        Act::Kind { minor } => {
            state.view.minor = minor;
            state.view.charm = None;
            state.view.creature = None;
        }
        Act::Charm(charm) => {
            state.view.charm = Some(charm);
            state.view.creature = None;
        }
        Act::Ask(question) => {
            if let Some((order, title, message)) = charm_page::question(state, question) {
                state.asked = Some(order);
                parts::ask(commands, skins, shell.root, title, &message);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)] // An action needs the fence, the owner and the typed text.
fn activate(
    event: On<Activate>,
    controls: Query<(&Does, Has<InteractionDisabled>)>,
    search: Query<&EditableText, With<CreatureSearch>>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    skins: Res<Skins>,
    mut state: ResMut<State>,
    mut commands: Commands,
) {
    if guard.allows(event.entity)
        && let Ok((Does(act), false)) = controls.get(event.entity)
    {
        let typed = (search.iter().next()).map(|field| field.value().to_string());
        perform(
            &owner,
            &mut state,
            &skins,
            &mut commands,
            act.clone(),
            typed,
        );
    }
}

/// The player's answer to the question of a charm action.
fn answered(event: On<parts::Answer>, mut state: ResMut<State>) {
    if let Some(order) = state.asked.take()
        && event.yes
    {
        // The action stays the chosen charm, as `Cyclopedia.Charms.redirect` keeps it.
        if order.question != Question::ResetAll {
            state.view.charm = Some(order.charm);
        }
        state.due = Some(order);
    }
}

fn toggle_tracking(
    event: On<ValueChange<bool>>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    skins: Res<Skins>,
    mut state: ResMut<State>,
    mut commands: Commands,
) {
    if guard.allows(event.source) {
        let act = Act::Track {
            checked: event.value,
        };
        perform(&owner, &mut state, &skins, &mut commands, act, None);
    }
}

fn typed_creature(
    event: On<ValueChange<String>>,
    buttons: Query<Entity, With<FindButton>>,
    mut commands: Commands,
) {
    for button in &buttons {
        if event.value.is_empty() {
            commands.entity(button).try_insert(InteractionDisabled);
        } else {
            commands.entity(button).try_remove::<InteractionDisabled>();
        }
    }
}

fn typed_target(event: On<ValueChange<String>>, mut state: ResMut<State>) {
    // Only a creature that is still in the list can get the charm.
    let text = event.value.to_lowercase();
    let listed = state.view.creature.filter(|picked| {
        (state.targets.iter())
            .any(|(race, name)| race == picked && name.to_lowercase().contains(&text))
    });
    state.view.creature = listed;
    state.view.filter.clone_from(&event.value);
}

fn picked_target(event: On<ValueChange<usize>>, guard: ModalGuard, mut state: ResMut<State>) {
    if guard.allows(event.source)
        && let Some((race, _)) = state.targets.get(event.value)
    {
        state.view.creature = Some(*race);
    }
}

#[allow(clippy::too_many_arguments)] // The keys act as the buttons do.
pub fn keyboard(
    mut events: MessageReader<bevy::input::keyboard::KeyboardInput>,
    focus: Res<InputFocus>,
    search: Query<&EditableText, With<CreatureSearch>>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    skins: Res<Skins>,
    mut state: ResMut<State>,
    mut commands: Commands,
) {
    for event in events.read() {
        if event.state != bevy::input::ButtonState::Pressed || event.repeat {
            continue;
        }
        if event.key_code == KeyCode::Escape
            && let Some(menu) = state.menu.take()
            && let Ok(mut menu) = commands.get_entity(menu)
        {
            menu.despawn();
            break;
        }
        if !state.shell.is_some_and(|shell| guard.allows(shell.root)) {
            continue;
        }
        let (act, typed) = match event.key_code {
            KeyCode::Escape => (Act::Close, None),
            KeyCode::Enter | KeyCode::NumpadEnter => {
                let Some(field) = focus.get().and_then(|id| search.get(id).ok()) else {
                    continue;
                };
                (Act::Find, Some(field.value().to_string()))
            }
            _ => continue,
        };
        perform(&owner, &mut state, &skins, &mut commands, act, typed);
        break;
    }
}

pub(super) fn clear_focus(focus: &mut InputFocus, root: Entity, parents: &Query<&ChildOf>) {
    let mut current = focus.get();
    while let Some(entity) = current {
        if entity == root {
            focus.clear();
            return;
        }
        current = parents.get(entity).ok().map(ChildOf::parent);
    }
}
