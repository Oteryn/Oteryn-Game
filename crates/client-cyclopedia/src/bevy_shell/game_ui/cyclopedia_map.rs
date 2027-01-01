//! The Map tab of the Cyclopedia (`tab/map/map.otui`): the marks and views on the left, the
//! navigation rose with the floors, and the world map around the player. The exploration of the
//! current subarea, which OTClient does not have, stands below the navigation.
mod areas;
mod captions;
mod drive;
pub mod overlay;
pub mod places;
mod show;
pub mod terrain;
mod widgets;
use super::parts::Amount;
use super::{
    super::{
        owner::{HostOwner, Phase},
        ui::Skins,
    },
    modal::ModalGuard,
};
use bevy::{
    input_focus::InputFocus,
    picking::{
        events::{PointerDrag, PointerDragEnd, PointerPress, PointerScroll},
        pointer::PointerButton,
    },
    prelude::*,
    ui::RelativeCursorPosition,
    ui_widgets::{Activate, ValueChange},
    window::PrimaryWindow,
};
use captions::caption;
use oteryn_client_runtime::cyclopedia_map::geometry::{Area, Request};
use oteryn_client_ui::{
    cyclopedia_map::{Intent, Panel},
    localization::{Language, current},
};
use oteryn_client_ui_bevy as source;
use terrain::Sight;
use widgets::{View, build};

/// The last floor with a satellite view (`SEA_FLOOR`).
pub const SEA: i8 = 7;
/// The zoom of the opened map and its limits (`map.otui`).
const ZOOM: i8 = 1;
const ZOOMS: (i8, i8) = (-1, 5);
/// The marks after the twenty icons of the player: a quest mark of the server and a noted one.
pub const QUEST: u8 = 20;
pub const PERSONAL: u8 = 21;
/// The NPCs the player has met and the houses of the towns.
pub const NPC: u8 = 22;
pub const HOUSE: u8 = 23;
const MARKS: u8 = 24;

/// A button or check box of the tab.
#[derive(Clone, Copy, Component, Debug, PartialEq, Eq)]
pub enum Control {
    Mark(u8),
    ShowAll,
    Surface,
    Map,
    Areas,
    Rose(i32, i32),
    Zoom(i8),
    Floor(i8),
    Explore(Intent),
    Raids,
}

/// A pressed Donate button that has not been sent yet.
#[derive(Clone, Copy)]
pub enum Donation {
    /// Typed or pasted digits are still on their way to the amount.
    Typed,
    /// The gold the player approved; the server answers something else first.
    Approved(u32),
}

#[derive(Resource)]
pub struct State {
    pub view: Option<View>,
    /// The client's answers and refusals in this frame.
    panel: Panel,
    generation: u64,
    pub language: Language,
    /// Where the player stood in the last frame; the camera follows each step.
    player: Option<(i32, i32, i16)>,
    pub camera: (i32, i32),
    pub floor: i8,
    pub zoom: i8,
    /// The camera and whether the pointer moved since the press.
    grab: Option<(i32, i32)>,
    dragged: bool,
    /// The size of the map area.
    pub size: UVec2,
    marks: u32,
    show_all: bool,
    /// The chosen view, unknown until the map files tell whether there is a satellite view.
    pub surface: Option<bool>,
    /// The visibility of the floors below, in percent.
    pub separator: u8,
    /// Tint every known area, not only the chosen one.
    pub areas: bool,
    pub regions: Vec<Area>,
    pub subareas: Vec<Area>,
    region: Option<u32>,
    pub subarea: Option<u32>,
    /// The pages of area lists still to ask for: the parent, 0 for the regions, and the cursor.
    lists: Vec<(u32, u16)>,
    want_footprint: bool,
    /// The atlas request on its way.
    sent: Option<Request>,
    /// Show the chosen area in the middle once its tiles are known.
    pub centre: bool,
    /// The exploration of the player's subarea has been asked for.
    pub explored: bool,
    /// Where the player stood when it was asked for last: another step can lead to another subarea.
    explored_at: Option<(i32, i32, i16)>,
    /// The regions were asked for again, because another request stood in the way.
    regions_again: bool,
    /// The continuation of the area atlas asked for last.
    pub atlas: Option<u32>,
    pub donate: Option<Donation>,
    pub gold: u32,
    notice: &'static str,
}
impl Default for State {
    fn default() -> Self {
        Self {
            view: None,
            panel: Panel::default(),
            generation: 0,
            language: Language::default(),
            player: None,
            camera: (0, 0),
            floor: SEA,
            zoom: ZOOM,
            grab: None,
            dragged: false,
            size: UVec2::ZERO,
            marks: 0,
            show_all: false,
            surface: None,
            separator: 100,
            areas: false,
            regions: Vec::new(),
            subareas: Vec::new(),
            region: None,
            subarea: None,
            lists: Vec::new(),
            want_footprint: false,
            sent: None,
            centre: false,
            explored: false,
            explored_at: None,
            regions_again: false,
            atlas: None,
            donate: None,
            gold: 1,
            notice: "",
        }
    }
}
impl State {
    pub fn sight(&self) -> Sight {
        Sight {
            centre: self.camera,
            floor: self.floor,
            zoom: self.zoom,
            size: self.size,
        }
    }
    /// The shown exploration can belong to another subarea than the one the player is in.
    fn walked_on(&self) -> bool {
        self.explored_at.is_some() && self.explored_at != self.player
    }
    fn look_at(&mut self, (x, y): (i32, i32)) {
        self.camera = (x.clamp(0, 65535), y.clamp(0, 65535));
    }
    /// The area whose tiles are tinted: the chosen subarea or its region.
    pub fn area(&self) -> Option<u32> {
        self.subarea.or(self.region)
    }
    fn go_to_floor(&mut self, floor: i8) {
        if self.floor != floor {
            self.floor = floor;
            self.want_footprint = self.area().is_some();
        }
    }
    fn zoom_by(&mut self, step: i8) {
        self.zoom = (self.zoom + step).clamp(ZOOMS.0, ZOOMS.1);
    }
}

pub fn install(app: &mut App) {
    app.init_resource::<State>()
        .init_resource::<terrain::Cache>()
        .init_resource::<places::Places>()
        .init_resource::<ButtonInput<KeyCode>>()
        .init_resource::<InputFocus>()
        .add_systems(
            Update,
            (
                window,
                keyboard,
                follow,
                drive::drive,
                drive::donate,
                places::meet,
                places::settle,
                terrain::paint,
                areas::hover,
                overlay::tint,
                overlay::marks,
                overlay::place,
                show::show,
            )
                .chain(),
        );
}

/// Opens and closes the window with the client's state. A new language builds it again.
fn window(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    skins: Res<Skins>,
    floors: Option<Res<super::art::MapStrips>>,
    mut state: ResMut<State>,
    mut focus: ResMut<InputFocus>,
    parents: Query<&ChildOf>,
) {
    let generation = owner.generation();
    let panel = owner
        .play
        .as_ref()
        .filter(|_| owner.phase == Phase::Playing)
        .and_then(|play| play.link.cyclopedia_atlas_panel());
    let open = panel.is_some();
    let same = open && state.generation == generation;
    if let Some(view) = &state.view
        && !(same && state.language == current())
    {
        let overlay = view.overlay;
        if focus
            .get()
            .is_some_and(|focused| parents.iter_ancestors(focused).any(|root| root == overlay))
        {
            focus.clear();
        }
        commands.entity(overlay).try_despawn();
        state.view = None;
        if !same {
            *state = State::default();
        }
    }
    let Some(panel) = panel else {
        return;
    };
    state.panel = panel;
    if state.view.is_none() {
        state.generation = generation;
        state.language = current();
        let strip = floors.and_then(|strips| strips.floors.clone());
        state.view = Some(build(&mut commands, &skins, generation, strip, state.gold));
    }
}

pub fn keyboard(
    keys: Res<ButtonInput<KeyCode>>,
    owner: NonSend<HostOwner>,
    state: Res<State>,
    guard: ModalGuard,
) {
    if owner.phase == Phase::Playing
        && !owner.input_locked()
        && let Some(play) = &owner.play
        && let Some(view) = &state.view
        && guard.allows(view.overlay)
        && keys.just_pressed(KeyCode::Escape)
    {
        play.link.cyclopedia_atlas_close();
    }
}

/// The map opens at the player and goes along with each step, but not under a dragging hand
/// (`onUpdateCameraPosition`).
fn follow(
    owner: NonSend<HostOwner>,
    mut state: ResMut<State>,
    cache: Res<terrain::Cache>,
    nodes: Query<&ComputedNode>,
) {
    let (Some(view), Some(play)) = (state.view, &owner.play) else {
        return;
    };
    if let Ok(node) = nodes.get(view.map) {
        let size = (node.size() * node.inverse_scale_factor()).round();
        let size = size.as_uvec2().min(UVec2::splat(2048));
        if state.size != size {
            state.size = size;
        }
    }
    let player = play.view.satellite_player();
    if state.player != Some(player) {
        state.player = Some(player);
        if !state.dragged {
            state.look_at((player.0, player.1));
        }
        state.go_to_floor(player.2.clamp(0, 15) as i8);
        // The player approved the gold for the subarea that was shown.
        if state.walked_on() && state.donate.take().is_some() {
            state.notice = "You moved. Donate again for the area you are in";
        }
    }
    // Below the ground and without satellite files only the Map View is left.
    if let Some(satellite) = cache.satellite(state.floor)
        && (state.surface.is_none() || !satellite && state.surface == Some(true))
    {
        state.surface = Some(satellite);
    }
}

/// Whether a control of the tab may act now.
fn ready(owner: &HostOwner, state: &State, guard: &ModalGuard, entity: Entity) -> bool {
    owner.phase == Phase::Playing
        && !owner.input_locked()
        && state.view.is_some()
        && state.generation == owner.generation()
        && guard.allows(entity)
}

fn pressed(
    event: On<Activate>,
    controls: Query<&Control>,
    owner: NonSend<HostOwner>,
    mut state: ResMut<State>,
    guard: ModalGuard,
) {
    if !ready(&owner, &state, &guard, event.entity) {
        return;
    }
    let (Ok(control), Some(play)) = (controls.get(event.entity), &owner.play) else {
        return;
    };
    match *control {
        Control::Mark(id) => {
            state.marks ^= 1 << id;
            state.show_all = state.marks == (1 << MARKS) - 1;
        }
        Control::Rose(x, y) => {
            // `Cyclopedia.moveMap`: five tiles, or ten when a pixel shows two.
            let tiles = if state.zoom < 0 { 10 } else { 5 };
            let (camera_x, camera_y) = state.camera;
            state.look_at((camera_x + x * tiles, camera_y + y * tiles));
        }
        Control::Zoom(step) => state.zoom_by(step),
        Control::Floor(step) => {
            let floor = (state.floor + step).clamp(0, 15);
            state.go_to_floor(floor);
        }
        Control::Explore(Intent::Donate) => state.donate = Some(Donation::Typed),
        Control::Explore(intent) => play.link.cyclopedia_map_request(intent),
        Control::Raids => play.link.cyclopedia_raid_warnings_refresh(true),
        Control::ShowAll | Control::Surface | Control::Map | Control::Areas => {}
    }
}

fn ticked(
    event: On<ValueChange<bool>>,
    controls: Query<&Control>,
    owner: NonSend<HostOwner>,
    mut state: ResMut<State>,
    guard: ModalGuard,
) {
    if !ready(&owner, &state, &guard, event.source) {
        return;
    }
    match controls.get(event.source) {
        Ok(Control::ShowAll) => {
            state.show_all = event.value;
            state.marks = if event.value { (1 << MARKS) - 1 } else { 0 };
        }
        // Radio buttons: a click on the chosen one leaves it chosen.
        Ok(Control::Surface) => state.surface = Some(true),
        Ok(Control::Map) => state.surface = Some(false),
        Ok(Control::Areas) => {
            state.areas = event.value;
            state.atlas = None;
        }
        _ => {}
    }
}

fn separated(
    event: On<ValueChange<f32>>,
    owner: NonSend<HostOwner>,
    mut state: ResMut<State>,
    guard: ModalGuard,
) {
    if ready(&owner, &state, &guard, event.source) && event.value.is_finite() {
        state.separator = event.value.round().clamp(0., 100.) as u8;
    }
}

fn gold_changed(event: On<ValueChange<u32>>, mut state: ResMut<State>) {
    state.gold = event.value;
}

/// The first entry of both combo boxes chooses nothing.
fn region_chosen(
    event: On<ValueChange<usize>>,
    owner: NonSend<HostOwner>,
    mut state: ResMut<State>,
    guard: ModalGuard,
) {
    if !ready(&owner, &state, &guard, event.source) {
        return;
    }
    let region = event
        .value
        .checked_sub(1)
        .and_then(|index| state.regions.get(index))
        .map(|area| area.id);
    state.region = region;
    state.subarea = None;
    state.subareas.clear();
    state.lists.retain(|(parent, _)| *parent == 0);
    state.lists.extend(region.map(|region| (region, 0)));
    state.choose();
}

fn subarea_chosen(
    event: On<ValueChange<usize>>,
    owner: NonSend<HostOwner>,
    mut state: ResMut<State>,
    guard: ModalGuard,
) {
    if !ready(&owner, &state, &guard, event.source) {
        return;
    }
    state.subarea = event
        .value
        .checked_sub(1)
        .and_then(|index| state.subareas.get(index))
        .map(|area| area.id);
    state.choose();
}

impl State {
    /// Shows the chosen area, or the player again when nothing is chosen.
    fn choose(&mut self) {
        self.notice = "";
        self.want_footprint = self.area().is_some();
        self.centre = self.want_footprint;
        if !self.want_footprint {
            self.player = None;
        }
    }
}

fn grabbed(event: On<PointerPress>, mut state: ResMut<State>) {
    if event.button == PointerButton::Primary {
        state.grab = Some(state.camera);
        state.dragged = false;
        state.centre = false;
    }
}

fn dragged(
    event: On<PointerDrag>,
    owner: NonSend<HostOwner>,
    mut state: ResMut<State>,
    guard: ModalGuard,
    nodes: Query<&ComputedNode>,
    windows: Query<&Window, With<PrimaryWindow>>,
) {
    if event.button != PointerButton::Primary || !ready(&owner, &state, &guard, event.entity) {
        return;
    }
    let (Some(from), Ok(node)) = (state.grab, nodes.get(event.entity)) else {
        return;
    };
    // The pointer counts pixels of the window, the map those of the scaled interface.
    let factor = windows.single().map_or(1., Window::scale_factor) * node.inverse_scale_factor();
    let tiles = event.distance.as_dvec2() * f64::from(factor) / state.sight().scale();
    state.dragged = true;
    state.look_at((
        from.0 - tiles.x.round() as i32,
        from.1 - tiles.y.round() as i32,
    ));
}

fn released(event: On<PointerDragEnd>, mut state: ResMut<State>) {
    if event.button == PointerButton::Primary {
        state.grab = None;
        state.dragged = false;
    }
}

/// The wheel zooms; with Ctrl it changes the floor (`UIMinimap:onMouseWheel`).
fn wheel(
    mut event: On<PointerScroll>,
    owner: NonSend<HostOwner>,
    keys: Res<ButtonInput<KeyCode>>,
    mut state: ResMut<State>,
    guard: ModalGuard,
) {
    if event.y == 0. || !ready(&owner, &state, &guard, event.entity) {
        return;
    }
    let up = event.y > 0.;
    if keys.any_pressed([KeyCode::ControlLeft, KeyCode::ControlRight]) {
        let floor = (state.floor + if up { 1 } else { -1 }).clamp(0, 15);
        state.go_to_floor(floor);
    } else {
        state.zoom_by(if up { 1 } else { -1 });
    }
    event.propagate(false);
}

/// A click walks to the tile or mark; the right button edits the mark there. While every area
/// shows, a click on one chooses it.
fn clicked(
    event: On<PointerClick>,
    mut owner: NonSendMut<HostOwner>,
    mut state: ResMut<State>,
    guard: ModalGuard,
    maps: Query<&RelativeCursorPosition>,
    flags: Query<&overlay::Flag>,
) {
    if state.dragged || !ready(&owner, &state, &guard, event.entity) {
        return;
    }
    let under = maps.get(event.entity).ok().and_then(|map| map.normalized);
    let flag = flags.get(event.original_event_target()).ok();
    let Some((x, y)) = flag.map(|flag| flag.0).or_else(|| {
        let point = (under? + Vec2::splat(0.5)) * state.size.as_vec2();
        Some(state.sight().tile(point))
    }) else {
        return;
    };
    if event.button == PointerButton::Primary
        && state.areas
        && flag.is_none()
        && let Some(area) = state.area_at((x, y))
    {
        state.pick(&area);
        return;
    }
    let at = (x, y, i16::from(state.floor));
    let Some(play) = &mut owner.play else {
        return;
    };
    if play.view.gameplay_input_blocked(&play.link) {
        return;
    }
    match event.button {
        PointerButton::Primary => {
            play.view.drop_replaced_walks(&play.link);
            play.view.map_walk(at);
        }
        PointerButton::Secondary => {
            if let Some(binding) = play.view.minimap_marker_edit_binding(at) {
                play.view.request_minimap_marker_edit(at, binding);
            }
        }
        PointerButton::Middle => {}
    }
}
