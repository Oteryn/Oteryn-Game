//! The Wheel of Destiny window with the tabs Wheel, Gem Atelier and Fragment Workshop, laid out
//! as OTClient's `game_wheel`. The server owns every rule, price and outcome.
pub mod art;
pub mod atelier;
pub mod perks;
pub mod presets;
pub mod round;
mod shell;
pub mod vessels;
pub mod wording;
mod workshop;
use super::{
    super::{owner::HostOwner, ui::Skins},
    GameModal,
    modal::ModalGuard,
    parts::{self, Answer, List, Picture},
};
use crate::bevy_shell::local_art::LocalArt;
use crate::play::{NewWheelPreset, PlayLink, WheelChange, WheelControl};
use bevy::{
    input::{ButtonState, keyboard::KeyboardInput},
    input_focus::{FocusCause, InputFocus},
    prelude::*,
    text::EditableText,
    ui::RelativeCursorPosition,
    ui_widgets::Activate,
};
use oteryn_client_ui::wheel_allocation::{self as model, WheelCommand, WheelPanel, diagram, gems};
use std::time::Duration;

pub const WHEEL: usize = 0;
pub const GEMS: usize = 1;
pub const WORKSHOP: usize = 2;

/// How long a button is held before it repeats, and how often it then repeats.
pub const HOLD: Duration = Duration::from_millis(500);
const REPEAT: Duration = Duration::from_millis(30);

pub type Gem = [u8; 16];
pub type Modifier = (u8, u16);

/// What a button of the window does.
#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Ok,
    Apply,
    Reset,
    Close,
    Refresh,
    Retry,
    GiftStatus,
    PresetVessel(u8),
    /// Closes the window without changes and opens the Store.
    Store,
    /// The presets on the tab of the round picture, from any tab.
    Presets,
    /// Another page of the gems or mods of the open tab.
    Page(usize),
    /// The perk lists beside the wheel, or the summary in their place.
    Fold,
    Information(bool),
    /// The revelation perk of a corner.
    Perk(usize),
    Vessel(u8),
    /// The Gem Atelier for this vessel.
    ChangeGem(u8),
    Reveal(u8),
    Lock(Gem, bool),
    Place(Gem, u8),
    Remove(u8),
    Destroy(Gem),
    Reshape(Gem, Modifier),
    KeepReshape(bool),
    /// The Fragment Workshop at this modifier.
    Workshop(Modifier),
    Enhance(Modifier, u8),
    Preset(presets::Action),
}
#[derive(Clone, Component, Debug, PartialEq)]
pub struct Control(pub Kind);
/// A button that changes the points of the chosen slice while it is held.
#[derive(Clone, Copy, Component, Debug, PartialEq)]
pub struct Step(pub WheelChange);
/// The round picture.
#[derive(Component)]
pub struct Round;

/// What the player chose on the wheel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Pick {
    #[default]
    None,
    Slice(usize),
    Vessel(u8),
    Perk(usize),
}

/// The asking side of a question; it lives until the answer.
#[derive(Clone, Component, Debug, PartialEq)]
enum Asked {
    /// The operation the server's prices are known for: a reshape or the end of a gem.
    Review,
    DeletePreset(String),
    /// Save the draft into the first preset before the second one is loaded?
    SwitchPreset(String, String),
}

#[derive(Default)]
pub struct GemFilter {
    pub search: String,
    pub quality: Option<u8>,
    pub locked: bool,
    pub gem: Option<Gem>,
    pub vessel: Option<u8>,
    /// The page the player turned to; without one the chosen gem's page is shown.
    pub page: Option<usize>,
}
#[derive(Default)]
pub struct ShopFilter {
    pub search: String,
    pub filter: usize,
    pub modifier: Option<Modifier>,
    pub page: Option<usize>,
}

/// OK or Apply waits for the server's preview of exactly these points and vessels, and then for
/// the answer to the save.
struct Saving {
    points: [u16; 36],
    vessels: [Option<Gem>; 4],
    /// The window closes after the save.
    close: bool,
    /// The save on its way.
    sent: Option<WheelCommand>,
}

#[derive(Resource, Default)]
pub struct State {
    generation: u64,
    pub window: Option<shell::Window>,
    /// The panel the window shows.
    pub seen: Option<WheelPanel>,
    level: Option<u32>,
    /// The player changed something the panel does not hold.
    touched: bool,
    pub tab: usize,
    pick: Pick,
    pub hover: Option<usize>,
    summary: bool,
    pub presets: bool,
    pub gems: GemFilter,
    pub shop: ShopFilter,
    pub dialog: Option<presets::Dialog>,
    pub review: Option<Entity>,
    saving: Option<Saving>,
    pub hold: Option<(WheelChange, Duration)>,
    /// The drawn gems, by quality.
    images: Vec<Handle<Image>>,
    /// The player's own pictures of the wheel, when the folder has them.
    pub faces: Option<round::art::Faces>,
}
impl State {
    /// A window opens on the wheel with nothing chosen, as OTClient's does.
    pub fn open(&mut self, generation: u64, window: shell::Window) {
        *self = Self {
            generation,
            window: Some(window),
            touched: true,
            images: std::mem::take(&mut self.images),
            faces: self.faces.take(),
            ..default()
        };
    }
    pub fn show_tab(&mut self, tab: usize) {
        self.tab = tab;
        self.pick = Pick::None;
        self.hover = None;
        self.hold = None;
        self.touched = true;
    }
    /// Draws the open tab anew, for filters the player did not type himself.
    fn rebuild(&mut self) {
        if let Some(window) = &mut self.window {
            window.rebuild();
        }
    }
}

/// What the parts of the window draw from.
pub struct Draw<'a> {
    skins: &'a Skins,
    pub panel: &'a WheelPanel,
    pub state: &'a State,
}
impl Draw<'_> {
    /// The gem as its item looks in the backpack.
    pub fn gem(&self, quality: u8) -> Picture {
        if let Some(item) = wording::gem_item(self.panel, quality) {
            return item;
        }
        self.state
            .images
            .get(usize::from(quality))
            .map_or(Picture::Unknown, |image| Picture::Image(image.clone()))
    }
}

/// Which page is shown and how many there are, for `count` cells of which one may be selected.
fn page(
    count: usize,
    size: usize,
    wanted: Option<usize>,
    selected: Option<usize>,
) -> (usize, usize) {
    let pages = count.div_ceil(size).max(1);
    let page = wanted.or(selected.map(|index| index / size)).unwrap_or(0);
    (page.min(pages - 1), pages)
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
    app.init_resource::<State>()
        .add_message::<KeyboardInput>()
        .add_systems(
            Update,
            (
                keyboard,
                hover,
                hold,
                project,
                presets::project_dialog,
                presets::examples,
            )
                .chain()
                .after(parts::FieldChanges),
        );
}

fn inside(mut entity: Option<Entity>, ancestor: Entity, parents: &Query<&ChildOf>) -> bool {
    while let Some(current) = entity {
        if current == ancestor {
            return true;
        }
        entity = parents.get(current).ok().map(ChildOf::parent);
    }
    false
}

/// Whether a click that changes the wheel is taken now: nothing else is on its way, and OK or
/// Apply does not wait for the points it saves.
fn changeable(panel: &WheelPanel, state: &State) -> bool {
    panel.ready()
        && panel.gems.pending.is_none()
        && panel.gems.review.is_none()
        && state.saving.is_none()
}

/// Whether a click on a gem or a mod is taken now. The points also wait for no preview then: the
/// server's prices are compared with the state that it just confirmed.
fn gems_changeable(panel: &WheelPanel, state: &State) -> bool {
    changeable(panel, state) && panel.diagram.pending.is_none()
}

/// What stays as it is while OK or Apply waits for the points it saves.
fn alters(kind: &Kind) -> bool {
    use presets::Action;
    match kind {
        Kind::Close
        | Kind::Retry
        | Kind::GiftStatus
        | Kind::Store
        | Kind::Presets
        | Kind::Page(_)
        | Kind::Fold
        | Kind::Information(_)
        | Kind::Perk(_)
        | Kind::Vessel(_)
        | Kind::ChangeGem(_)
        | Kind::Workshop(_)
        | Kind::Preset(Action::Export | Action::Copy(_) | Action::Cancel) => false,
        Kind::Ok
        | Kind::Apply
        | Kind::Reset
        | Kind::Refresh
        | Kind::PresetVessel(_)
        | Kind::Reveal(_)
        | Kind::Lock(..)
        | Kind::Place(..)
        | Kind::Remove(_)
        | Kind::Destroy(_)
        | Kind::Reshape(..)
        | Kind::KeepReshape(_)
        | Kind::Enhance(..)
        | Kind::Preset(_) => true,
    }
}

/// The link of the running game, while the player may act in the window.
fn acting<'a>(owner: &'a HostOwner, state: &State) -> Option<&'a PlayLink> {
    let play = owner.play.as_ref()?;
    (state.generation == owner.generation()
        && !owner.input_locked()
        && !play.view.gameplay_input_blocked(&play.link))
    .then_some(&play.link)
}

#[allow(clippy::too_many_arguments)]
fn project(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    skins: Res<Skins>,
    mut state: ResMut<State>,
    mut focus: ResMut<InputFocus>,
    mut images: ResMut<Assets<Image>>,
    local: Option<Res<LocalArt>>,
    mut lists: Query<&mut List>,
    parents: Query<&ChildOf>,
    guard: ModalGuard,
) {
    let link = owner.play.as_ref().map(|play| &play.link);
    let root = state.window.as_ref().map(|window| window.root);
    let open = link.is_some_and(|link| link.wheel_panel().open);
    if let Some(root) = root
        && (!open || state.generation != owner.generation())
    {
        if inside(focus.get(), root, &parents) {
            focus.clear();
        }
        if let Some(dialog) = &state.dialog {
            commands.entity(dialog.root).try_despawn();
        }
        commands.entity(root).try_despawn();
        state.window = None;
        state.dialog = None;
        state.review = None;
        state.seen = None;
        state.saving = None;
        state.hold = None;
    }
    let Some(link) = link.filter(|_| open) else {
        return;
    };
    if !owner.input_locked() && guard.allows_focus(state.window.as_ref().map(|window| window.root))
    {
        link.wheel_poll_preview();
    }
    if state.window.is_some() && (state.tab != WHEEL || matches!(state.pick, Pick::Vessel(_))) {
        // Reads the gems' values, ends an old review and resumes a waiting reshape.
        link.gem_control_bound(&link.wheel_panel(), None);
    }
    save_when_ready(&owner, &mut state, link);
    let panel = link.wheel_panel();
    if !panel.open {
        return;
    }
    if state.images.is_empty() {
        state.images = (0..3)
            .map(|quality| images.add(wording::gem_image(quality)))
            .collect();
        state.faces = local.and_then(|local| round::art::Faces::load(&local));
    }
    if state.window.is_none() {
        let window = shell::build(&mut commands, &skins);
        state.open(owner.generation(), window);
    }
    review(&mut commands, &skins, &mut state, &panel);
    let level = link.weapon_filter_character().0;
    if !state.touched && state.level == level && state.seen.as_ref() == Some(&panel) {
        return;
    }
    state.touched = false;
    state.level = level;
    atelier::settle(&mut state, &panel);
    workshop::settle(&mut state, &panel);
    if let Some(mut window) = state.window.take() {
        let draw = Draw {
            skins: &skins,
            panel: &panel,
            state: &state,
        };
        window.show(&mut commands, &draw, &mut images, &mut lists);
        state.window = Some(window);
    }
    state.seen = Some(panel);
}

/// OK and Apply right after the last click: the server's preview of the points comes first. The
/// window of OK closes when the server took the points, so a refusal is still read in it.
fn save_when_ready(owner: &HostOwner, state: &mut State, link: &PlayLink) {
    let Some(saving) = &state.saving else {
        return;
    };
    let close = saving.close;
    let panel = link.wheel_panel();
    // A refused save puts the server's own points back.
    let confirmed = panel.points == saving.points && panel.vessels == saving.vessels;
    if saving.sent.is_some() {
        if panel.pending == saving.sent {
            return;
        }
        state.saving = None;
        state.touched = true;
        if close && confirmed && !panel.dirty() && panel.synchronized && panel.retry.is_none() {
            link.wheel_control_bound(&panel, WheelControl::Close);
        }
        return;
    }
    let reading = panel.pending.is_some()
        || panel.gems.pending.is_some()
        || panel.diagram.pending.is_some()
        || diagram::needs_query(&panel);
    if panel.dirty()
        && confirmed
        && reading
        && panel.retry.is_none()
        && diagram::metadata(&panel).is_some()
    {
        return;
    }
    let waiting = state.saving.take();
    state.touched = true;
    if panel.dirty() {
        // Without a save the reason stands in the status line; the window stays open with the
        // points. Points that are not those the player confirmed wait for another OK.
        if confirmed
            && diagram::current(&panel).is_some_and(|reply| reply.draft_valid)
            && acting(owner, state).is_some()
            && link.wheel_control_bound(&panel, WheelControl::Save)
            && let Some(sent) = link.wheel_panel().pending
        {
            state.saving = waiting.map(|saving| Saving {
                sent: Some(sent),
                ..saving
            });
        }
    } else if close {
        link.wheel_control_bound(&panel, WheelControl::Close);
    }
}

/// Asks the player about a prepared reshape or the end of a gem.
pub fn review(commands: &mut Commands, skins: &Skins, state: &mut State, panel: &WheelPanel) {
    match (&panel.gems.review, state.review) {
        (Some(review), None) => {
            let Some(root) = state.window.as_ref().map(|window| window.root) else {
                return;
            };
            let asking = commands
                .spawn((Asked::Review, ChildOf(root)))
                .observe(answered)
                .id();
            let reshape =
                review.command.kind == model::atelier::v2::COMMAND_TYPE_ATELIER_V2_RESHAPE;
            let (title, message) = if reshape {
                (tr!("Reshape Mod"), wording::reshape_question(panel))
            } else {
                (
                    tr!("Destroy Gem"),
                    tr!("Are you sure you want to destroy this gem?").to_owned(),
                )
            };
            parts::ask(commands, skins, asking, title, &message);
            state.review = Some(asking);
        }
        (None, Some(asking)) => {
            // Expired or overtaken by another state: the box goes with its owner.
            commands.entity(asking).try_despawn();
            state.review = None;
        }
        _ => {}
    }
}

fn answered(
    event: On<Answer>,
    asked: Query<&Asked>,
    owner: NonSend<HostOwner>,
    mut state: ResMut<State>,
    mut commands: Commands,
) {
    let Ok(asked) = asked.get(event.owner) else {
        return;
    };
    commands.entity(event.owner).try_despawn();
    state.touched = true;
    if *asked == Asked::Review {
        state.review = None;
    }
    let Some(link) = acting(&owner, &state) else {
        return;
    };
    match asked {
        Asked::Review => {
            link.wheel_answer(event.yes);
        }
        Asked::DeletePreset(name) if event.yes => {
            link.wheel_preset_bound(&link.wheel_panel(), 2, [name.clone(), String::new()]);
        }
        Asked::DeletePreset(_) => {}
        Asked::SwitchPreset(from, to) => {
            link.wheel_switch_preset(to, event.yes.then(|| from.clone()));
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn activate(
    event: On<Activate>,
    controls: Query<&Control>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    mut state: ResMut<State>,
    skins: Res<Skins>,
    mut clipboard: Option<ResMut<bevy::clipboard::Clipboard>>,
    fields: Query<&EditableText>,
    mut commands: Commands,
) {
    if !guard.allows(event.entity) {
        return;
    }
    let Ok(Control(kind)) = controls.get(event.entity) else {
        return;
    };
    state.touched = true;
    if *kind == Kind::Preset(presets::Action::Accept)
        && presets::waits_for_text(&mut state, &fields)
    {
        return;
    }
    let text = match kind {
        Kind::Preset(presets::Action::Copy(line)) => {
            presets::copied_line(&state, *line).map(str::to_owned)
        }
        _ => None,
    };
    if let Some(text) = text {
        if let Some(clipboard) = &mut clipboard {
            let _ = clipboard.set_text(text);
        }
    } else {
        perform(&mut commands, &skins, &owner, &mut state, kind.clone());
    }
}

fn perform(
    commands: &mut Commands,
    skins: &Skins,
    owner: &HostOwner,
    state: &mut State,
    kind: Kind,
) {
    if kind == Kind::Close {
        // Cancel also takes back an OK that still waits.
        state.saving = None;
        state.hold = None;
        if state.generation == owner.generation()
            && !owner.input_locked()
            && let Some(play) = &owner.play
        {
            play.link
                .wheel_control_bound(&play.link.wheel_panel(), WheelControl::Close);
        }
        return;
    }
    let Some(link) = acting(owner, state) else {
        return;
    };
    if let Some(saving) = &mut state.saving
        && alters(&kind)
    {
        saving.close |= kind == Kind::Ok;
        return;
    }
    let server = |action| {
        link.wheel_control_bound(&link.wheel_panel(), action);
    };
    match kind {
        Kind::Close => {}
        Kind::Store => {
            // Points that are not saved yet are never thrown away by a look into the Store.
            if !link.wheel_panel().dirty() && state.saving.is_none() {
                server(WheelControl::Close);
                link.store_open_products();
            }
        }
        Kind::Presets => {
            if state.tab != WHEEL {
                state.show_tab(WHEEL);
            }
            state.presets = true;
        }
        Kind::Page(page) => {
            if state.tab == GEMS {
                state.gems.page = Some(page);
            } else {
                state.shop.page = Some(page);
            }
        }
        Kind::Ok | Kind::Apply => {
            let panel = link.wheel_panel();
            state.hold = None;
            state.saving = Some(Saving {
                points: panel.points,
                vessels: panel.vessels,
                close: kind == Kind::Ok,
                sent: None,
            });
        }
        Kind::Reset => server(WheelControl::Reset),
        Kind::Refresh => server(WheelControl::Refresh),
        Kind::Retry => server(WheelControl::Retry),
        Kind::GiftStatus => server(WheelControl::GiftStatus),
        Kind::PresetVessel(slot) => server(WheelControl::PresetVessel(slot)),
        Kind::Fold => state.summary = !state.summary,
        Kind::Information(shown) => state.presets = !shown,
        Kind::Perk(domain) => state.pick = Pick::Perk(domain),
        Kind::Vessel(slot) => {
            if state.tab == GEMS {
                atelier::choose_vessel(state, slot);
            } else {
                state.pick = Pick::Vessel(slot);
            }
        }
        Kind::ChangeGem(slot) => {
            state.show_tab(GEMS);
            state.gems = GemFilter::default();
            atelier::choose_vessel(state, slot);
        }
        Kind::Workshop(modifier) => {
            state.show_tab(WORKSHOP);
            state.shop = ShopFilter {
                modifier: Some(modifier),
                ..default()
            };
        }
        Kind::Reveal(quality) => {
            link.wheel_reveal(quality);
        }
        Kind::Lock(gem, locked) => {
            link.wheel_lock_gem(gem, locked);
        }
        Kind::Place(gem, slot) => {
            link.wheel_vessel(slot, Some(gem));
        }
        Kind::Remove(slot) => {
            link.wheel_vessel(slot, None);
        }
        Kind::Destroy(gem) => {
            link.wheel_destroy(gem);
        }
        Kind::Reshape(gem, modifier) => {
            link.wheel_reshape(gem, modifier);
        }
        Kind::KeepReshape(keep) => {
            link.resolve_reshape_bound(&link.wheel_panel(), !keep);
        }
        Kind::Enhance(modifier, grade) => {
            link.wheel_enhance(modifier, grade);
        }
        Kind::Preset(action) => presets::act(commands, skins, link, state, action),
    }
}

/// Escape closes the window without the unsaved points, Enter is OK.
pub fn keyboard(
    mut events: MessageReader<KeyboardInput>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    skins: Res<Skins>,
    mut state: ResMut<State>,
    fields: Query<&EditableText>,
    mut commands: Commands,
) {
    let Some(root) = state
        .dialog
        .as_ref()
        .map(|dialog| dialog.root)
        .or_else(|| state.window.as_ref().map(|window| window.root))
        .filter(|root| guard.allows(*root))
    else {
        events.clear();
        return;
    };
    let dialog = state
        .dialog
        .as_ref()
        .is_some_and(|dialog| dialog.root == root);
    let key = events
        .read()
        .filter(|event| event.state == ButtonState::Pressed && !event.repeat)
        .find_map(|event| match event.key_code {
            KeyCode::Escape => Some(false),
            KeyCode::Enter | KeyCode::NumpadEnter => Some(true),
            _ => None,
        });
    events.clear();
    let kind = match (key, dialog) {
        (None, _) => return,
        (Some(true), true) => Kind::Preset(presets::Action::Accept),
        (Some(false), true) => Kind::Preset(presets::Action::Cancel),
        (Some(true), false) => Kind::Ok,
        (Some(false), false) => Kind::Close,
    };
    state.touched = true;
    if kind == Kind::Preset(presets::Action::Accept) && presets::waits_for_text(&mut state, &fields)
    {
        return;
    }
    perform(&mut commands, &skins, &owner, &mut state, kind);
}

/// The slice under the pointer.
fn slice_under(cursor: &RelativeCursorPosition) -> Option<usize> {
    let point = cursor.normalized? + Vec2::splat(0.5);
    round::slice_at(point * round::SIZE as f32)
}

pub fn hover(
    rounds: Query<(Entity, &RelativeCursorPosition), With<Round>>,
    guard: ModalGuard,
    mut state: ResMut<State>,
) {
    let found = rounds
        .iter()
        .find(|(entity, _)| guard.allows(*entity))
        .and_then(|(_, cursor)| slice_under(cursor));
    if state.hover != found {
        state.hover = found;
        state.touched = true;
    }
}

/// A held "+1" or "-1" repeats until the button is released.
fn hold(
    buttons: Option<Res<ButtonInput<MouseButton>>>,
    owner: NonSend<HostOwner>,
    time: Res<Time<Real>>,
    mut state: ResMut<State>,
) {
    let Some((change, due)) = state.hold else {
        return;
    };
    if !buttons.is_some_and(|buttons| buttons.pressed(MouseButton::Left)) {
        state.hold = None;
        return;
    }
    if time.elapsed() >= due {
        state.hold = Some((change, time.elapsed() + REPEAT));
        step(&owner, &mut state, change);
    }
}

pub fn step(owner: &HostOwner, state: &mut State, change: WheelChange) {
    if let Pick::Slice(slice) = state.pick
        && state.saving.is_none()
        && let Some(link) = acting(owner, state)
    {
        link.wheel_points(slice, change);
    }
}
