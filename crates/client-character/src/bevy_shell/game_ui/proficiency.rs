//! The Weapon Proficiency window, laid out as OTClient's `game_proficiency`: the weapons with
//! their filters on the left, the perk tree of the chosen weapon on the right. The server owns
//! the progress, the perks and the shaping of the slots.
pub mod art;
pub mod draft;
pub mod filters;
pub mod shaping;
pub mod shell;
pub mod track;
mod tree;
mod weapons;
pub mod wording;
use super::{
    super::{
        owner::{HostOwner, Phase},
        ui::Skins,
    },
    GameModal,
    modal::ModalGuard,
    parts::{self, List},
};
use crate::play::feature_0195_weapon_proficiency::{
    protocol::receipt::{RecoveryGuidance, RecoveryPresentation},
    view::ProficiencyAction as ModelAction,
};
use bevy::{
    input_focus::InputFocus,
    prelude::*,
    ui::InteractionDisabled,
    ui_widgets::{Activate, ValueChange},
};
use oteryn_client_ui::weapon_proficiency::{Intent, WeaponProficiencyPanel};
use std::cmp::Reverse;

/// The perk tree or, on a server that has it, the shaping of the two slots.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Page {
    #[default]
    Perks,
    Shaping,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Ok,
    Apply,
    Reset,
    Close,
    /// The answers to the question of the close.
    SaveClose,
    DiscardClose,
    AcknowledgeNotice,
    LogoutToReconnect,
    Refresh,
    Filter(filters::Change),
    Page(Page),
    /// A row of the server's catalogue.
    Weapon(usize),
    Perk(usize, usize),
    Slot(u8),
    Offer(u8),
    Modify(usize),
    Shape(Intent),
}
#[derive(Component, Clone, Copy)]
pub struct Control {
    pub kind: Kind,
}
#[derive(Component)]
pub struct Overlay;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Question {
    Save,
    Clear(shaping::Clearing),
}

#[derive(Resource, Default)]
pub struct State {
    pub generation: u64,
    pub snapshot: Option<WeaponProficiencyPanel>,
    pub recovery_notice: Option<RecoveryPresentation>,
    recovery_guidance: Option<RecoveryGuidance>,
    pub window: Option<shell::Window>,
    pub draft: draft::Draft,
    pub dirty: bool,
    pub search: String,
    pub filters: filters::Filters,
    /// The catalogue rows the list shows, in its order.
    pub order: Vec<usize>,
    /// Whether the list goes back to its first row.
    top: bool,
    pub page: Page,
    /// The weapon the player chose, until the server can be asked about it.
    pub wanted: Option<u32>,
    /// What to ask next, and the open question.
    ask: Option<Question>,
    pub question: Option<(Entity, Question)>,
    /// The slot the player agreed to clear.
    confirmed: Option<shaping::Clearing>,
}

/// What the parts of the window draw from.
pub struct Draw<'a> {
    skins: &'a Skins,
    /// The panel with the perks the player chose but did not apply.
    pub panel: &'a WeaponProficiencyPanel,
    /// The panel as the server saved it.
    saved: &'a WeaponProficiencyPanel,
    pub state: &'a State,
}

/// A part of the window that is built again only when what it shows changes.
struct Region<T> {
    entity: Entity,
    shown: Option<T>,
}
impl<T: PartialEq> Region<T> {
    pub fn new(entity: Entity) -> Self {
        Self {
            entity,
            shown: None,
        }
    }
    fn show(&mut self, commands: &mut Commands, next: T, build: impl FnOnce(&mut Commands, &T)) {
        if self.shown.as_ref() != Some(&next) {
            commands.entity(self.entity).despawn_children();
            build(commands, &next);
            self.shown = Some(next);
        }
    }
}

pub fn install(app: &mut App) {
    track::install(app);
    app.init_resource::<State>()
        .add_message::<bevy::input::keyboard::KeyboardInput>()
        .add_systems(Update, (keyboard, project).chain());
}

type Presentation = (
    Option<WeaponProficiencyPanel>,
    Option<RecoveryPresentation>,
    Option<RecoveryGuidance>,
);
fn present(owner: &HostOwner) -> Presentation {
    owner
        .play
        .as_ref()
        .filter(|play| owner.phase == Phase::Playing && play.link.weapon_proficiency_is_open())
        .and_then(|play| play.link.weapon_proficiency_presentation())
        .map(|(panel, notice, guidance)| (Some(panel), notice, guidance))
        .unwrap_or_default()
}

/// The rows of the list: the most experience first, then by name.
pub fn listed(panel: &WeaponProficiencyPanel) -> Vec<usize> {
    let Some(page) = &panel.catalogue else {
        return Vec::new();
    };
    let mut rows = panel.visible_weapons();
    rows.retain(|row| page.entries[*row].definition != 0);
    rows.sort_by_key(|row| Reverse(page.entries[*row].experience));
    rows
}

/// The window opens with the weapon in the character's hand, else with the first of the list.
fn first_weapon(
    link: &crate::play::PlayLink,
    panel: Option<&WeaponProficiencyPanel>,
) -> Option<u32> {
    use oteryn_client_ui::equipment::{EquipmentSlot as E, ItemMoveDestination as D};
    let panel = panel.filter(|panel| panel.selected && panel.weapon == 0 && !panel.pending)?;
    let page = panel.catalogue.as_ref()?;
    // The item menu asked for a weapon before the list was there.
    if let Some(asked) = panel.asked
        && page.entries.iter().any(|entry| entry.definition == asked)
    {
        return Some(asked);
    }
    if u32::try_from(page.entries.len()).ok() != Some(page.total) {
        return None;
    }
    let held = link
        .equipment_slots()
        .iter()
        .filter(|slot| {
            slot.available && matches!(slot.destination, D::Equipment(E::LeftHand | E::RightHand))
        })
        .filter_map(|slot| slot.item.as_ref())
        .map(|item| item.item_definition_ref.get())
        .find(|held| page.entries.iter().any(|entry| entry.definition == *held));
    held.or_else(|| {
        listed(panel)
            .first()
            .map(|row| page.entries[*row].definition)
    })
}

#[allow(clippy::too_many_arguments)]
pub fn project(
    mut commands: Commands,
    mut owner: NonSendMut<HostOwner>,
    time: Res<Time<Real>>,
    skins: Res<Skins>,
    mut state: ResMut<State>,
    mut focus: ResMut<InputFocus>,
    parents: Query<&ChildOf>,
    children: Query<&Children>,
    mut lists: Query<&mut List>,
    mut scrolls: Query<&mut ScrollPosition>,
) {
    if let Some(play) = &owner.play
        && owner.phase == Phase::Playing
        && play.link.weapon_proficiency_is_open()
        && (!state.draft.applying
            // The next page is asked for even while OK waits for its weapon.
            || draft::reading_weapon(&play.link.weapon_proficiency_panel()))
        && !state.draft.queued()
    {
        play.link.weapon_proficiency_tick(std::time::Instant::now());
    }
    let (mut panel, mut notice, mut guidance) = present(&owner);
    if state.generation != owner.generation() || panel.is_none() {
        state.search.clear();
        state.page = Page::default();
        state.wanted = None;
        state.ask = None;
        state.confirmed = None;
    }
    if state.generation != owner.generation() {
        state.filters.forget();
    }
    if let (Some(panel), Some(play)) = (&panel, &owner.play)
        && state.filters.update(&play.link, panel, time.elapsed())
    {
        state.dirty = true;
    }
    draft::advance(&owner, &mut state, panel.as_ref());
    if state.draft.queued() {
        draft::resume(&mut owner, &mut state, panel.as_ref());
    }
    if panel.is_some()
        && let Some(play) = &owner.play
        && !play.view.gameplay_input_blocked(&play.link)
    {
        if state.wanted.is_none() {
            state.wanted = first_weapon(&play.link, panel.as_ref());
        }
        if draft::switch(&play.link, &mut state) {
            (panel, notice, guidance) = present(&owner);
        }
    }
    // A question about choices that are gone goes with them.
    if panel.is_none() || !state.draft.unsaved() {
        if state.ask == Some(Question::Save) {
            state.ask = None;
        }
        if let Some((question, _)) = state
            .question
            .take_if(|(_, about)| panel.is_none() || *about == Question::Save)
        {
            commands.entity(question).try_despawn();
        }
    }
    if !state.dirty
        && state.recovery_notice == notice
        && state.recovery_guidance == guidance
        && state.generation == owner.generation()
        && state.snapshot == panel
    {
        return;
    }
    if (state.generation != owner.generation() || panel.is_none())
        && let Some(window) = state.window.take()
    {
        let mut focused = focus.get();
        while let Some(entity) = focused {
            if entity == window.root {
                focus.clear();
                break;
            }
            focused = parents.get(entity).ok().map(ChildOf::parent);
        }
        commands.entity(window.root).try_despawn();
    }
    state.dirty = false;
    state.recovery_notice = notice;
    state.recovery_guidance = guidance;
    state.generation = owner.generation();
    if let Some(panel) = &panel {
        let mut projected = draft::projection(panel, &state.draft);
        projected.search.clone_from(&state.search);
        let mut order = listed(&projected);
        order.retain(|row| state.filters.rows.binary_search(row).is_ok());
        state.order = order;
        let mut window = state
            .window
            .take()
            .unwrap_or_else(|| shell::build(&mut commands, &skins, &state.filters));
        let draw = Draw {
            skins: &skins,
            panel: &projected,
            saved: panel,
            state: &state,
        };
        window.show(&mut commands, &draw, &mut lists);
        if state.top {
            for child in children.iter_descendants(window.list()) {
                if let Ok(mut scroll) = scrolls.get_mut(child)
                    && scroll.0.y != 0.
                {
                    scroll.0.y = 0.;
                }
            }
        }
        state.top = false;
        if let Some(question) = state.ask.take()
            && state.question.is_none()
        {
            let entity = ask(&mut commands, &skins, window.root, question);
            state.question = Some((entity, question));
        }
        state.window = Some(window);
    }
    state.snapshot = panel;
}

fn ask(commands: &mut Commands, skins: &Skins, owner: Entity, question: Question) -> Entity {
    match question {
        Question::Save => parts::ask(
            commands,
            skins,
            owner,
            tr!("Save?"),
            tr!(
                "You did not save the changes you have made to your perks.\n\nWould you like to save your perks?"
            ),
        ),
        Question::Clear(slot) => {
            parts::ask(commands, skins, owner, tr!("Clear Slot"), &slot.message())
        }
    }
}
fn answered(
    event: On<parts::Answer>,
    mut commands: Commands,
    mut owner: NonSendMut<HostOwner>,
    mut state: ResMut<State>,
) {
    let Some((entity, question)) = state.question.take() else {
        return;
    };
    commands.entity(entity).try_despawn();
    let kind = match (question, event.yes) {
        (Question::Save, true) => Kind::SaveClose,
        (Question::Save, false) => Kind::DiscardClose,
        (Question::Clear(slot), true) => {
            state.confirmed = Some(slot);
            Kind::Shape(Intent::ConfirmClear)
        }
        (Question::Clear(_), false) => return,
    };
    perform(&mut owner, &mut state, kind);
}

fn perform(owner: &mut HostOwner, state: &mut State, kind: Kind) {
    if owner.phase != Phase::Playing
        || owner.input_locked()
        || state.generation != owner.generation()
    {
        return;
    }
    if let (Some(play), Some(expected)) = (&owner.play, &state.snapshot)
        && (kind == Kind::Close || !play.view.gameplay_input_blocked(&play.link))
    {
        let expected = expected.clone();
        draft::perform(owner, state, &expected, kind);
    }
}
fn activate(
    event: On<Activate>,
    controls: Query<&Control, Without<InteractionDisabled>>,
    mut owner: NonSendMut<HostOwner>,
    mut state: ResMut<State>,
    guard: ModalGuard,
) {
    if guard.allows(event.entity)
        && let Ok(control) = controls.get(event.entity)
    {
        perform(&mut owner, &mut state, control.kind);
    }
}
pub fn keyboard(
    mut events: MessageReader<bevy::input::keyboard::KeyboardInput>,
    overlays: Query<Entity, With<Overlay>>,
    mut owner: NonSendMut<HostOwner>,
    mut state: ResMut<State>,
    guard: ModalGuard,
) {
    let escaped = events
        .read()
        .filter(|event| {
            event.state == bevy::input::ButtonState::Pressed
                && !event.repeat
                && event.key_code == KeyCode::Escape
                && overlays.iter().any(|entity| guard.allows(entity))
        })
        .count();
    // The toolbar button asks for the same close as Escape.
    let asked = usize::from(owner.take_window_request(
        crate::bevy_shell::controls::WindowRequest::Close("proficiency"),
    ));
    for _ in 0..escaped + asked {
        perform(&mut owner, &mut state, Kind::Close);
    }
}
