//! Explored-world overview. Ctrl+Alt+Z opens at the player; Alt with the arrows pans it.
use super::super::{
    owner::HostOwner,
    ui::{Skins, window_tree},
};
use crate::bevy_shell::gameplay_dialogs::popup::context_caption as caption;
use crate::bevy_shell::local_art::controls;
use crate::bevy_shell::ui::sheet;
use crate::play::feature_local_minimap::state::Marker;
use bevy::{prelude::*, ui::InteractionDisabled, ui_widgets::Activate};
use oteryn_client_ui::minimap::{HIGHEST_FLOOR, LOWEST_FLOOR};
use oteryn_client_ui_bevy as source;

/// The pixels of one tile at the largest scale.
const LARGEST_TILE: i32 = 16;

#[derive(Resource, Default)]
pub struct State {
    pub x: i32,
    pub y: i32,
    pub floor: i16,
    pub scale: i32,
    pub open: bool,
    pub panel: Option<Entity>,
    generation: u64,
    rendered: Option<(i32, i32, i16, i32, bool, u64, u64)>,
}
impl State {
    pub fn at(own: (i32, i32, i16)) -> Self {
        Self {
            x: own.0,
            y: own.1,
            floor: own.2,
            scale: 4,
            open: true,
            ..default()
        }
    }
    pub fn zoom(&mut self, inward: bool) {
        self.scale = if inward {
            self.scale.saturating_mul(2).min(LARGEST_TILE)
        } else {
            (self.scale / 2).max(1)
        };
    }
    pub fn change_floor(&mut self, up: bool) {
        self.floor = if up {
            oteryn_client_ui::minimap::floor_up(self.floor)
        } else {
            oteryn_client_ui::minimap::floor_down(self.floor)
        };
    }
    /// Whether the map is at the end of what this button changes.
    fn at_end(&self, action: Action) -> bool {
        match action {
            Action::Close => false,
            Action::In => self.scale >= LARGEST_TILE,
            Action::Out => self.scale <= 1,
            Action::Up => self.floor <= HIGHEST_FLOOR,
            Action::Down => self.floor >= LOWEST_FLOOR,
        }
    }
    // Exploration is ordered by (floor, x, y). Seek the visible y interval
    // separately for each column so distant cells never enter the render cache.
    pub fn visible_cells<'a>(
        &self,
        cells: &'a std::collections::BTreeMap<(i16, i32, i32), u8>,
    ) -> impl Iterator<Item = (&'a (i16, i32, i32), &'a u8)> {
        let floor = self.floor;
        let left = self.x.saturating_sub(240 / self.scale);
        let right = self.x.saturating_add(239 / self.scale);
        let top = self.y.saturating_sub(180 / self.scale);
        let bottom = self.y.saturating_add(179 / self.scale);
        (left..=right).flat_map(move |x| cells.range((floor, x, top)..=(floor, x, bottom)))
    }
    pub fn point(&self, x: i32, y: i32, floor: i16) -> Option<(f32, f32)> {
        let px = (i64::from(x) - i64::from(self.x)) as f32 * self.scale as f32 + 240.;
        let py = (i64::from(y) - i64::from(self.y)) as f32 * self.scale as f32 + 180.;
        (floor == self.floor && (0.0..480.).contains(&px) && (0.0..360.).contains(&py))
            .then_some((px, py))
    }
}
#[derive(Component, Clone, Copy)]
pub enum Action {
    Close,
    In,
    Out,
    Up,
    Down,
}
/// The actions of `window_tree::SATELLITE_MAP`.
fn action(name: &str) -> Option<Action> {
    match name {
        "close" => Some(Action::Close),
        "zoom_in" => Some(Action::In),
        "zoom_out" => Some(Action::Out),
        "floor_up" => Some(Action::Up),
        "floor_down" => Some(Action::Down),
        _ => None,
    }
}
pub fn install(app: &mut App) {
    app.init_resource::<State>().add_systems(Update, project);
}
fn buttons(
    event: On<Activate>,
    mut state: ResMut<State>,
    actions: Query<&Action>,
    guard: super::modal::ModalGuard,
) {
    if !guard.allows(event.entity) {
        return;
    }
    let Ok(action) = actions.get(event.entity) else {
        return;
    };
    match action {
        Action::Close => state.open = false,
        Action::In => state.zoom(true),
        Action::Out => state.zoom(false),
        Action::Up => state.change_floor(true),
        Action::Down => state.change_floor(false),
    }
}
fn project(
    mut commands: Commands,
    mut owner: NonSendMut<HostOwner>,
    keys: Res<ButtonInput<KeyCode>>,
    skins: Res<Skins>,
    mut state: ResMut<State>,
    guard: super::modal::ModalGuard,
    live: Option<Res<window_tree::Live>>,
) {
    let requested = owner.take_satellite_request();
    if owner.take_window_request(crate::bevy_shell::controls::WindowRequest::Close("map")) {
        state.open = false;
    }
    let Some(play) = owner.play.as_ref() else {
        state.open = false;
        if let Some(panel) = state.panel.take() {
            commands.entity(panel).despawn();
        }
        state.rendered = None;
        return;
    };
    if state.generation != owner.generation() {
        state.open = false;
        state.generation = owner.generation();
    }
    if requested && !state.open {
        // Replacing State would lose the old panel entity, which keeps blocking input.
        if let Some(panel) = state.panel.take() {
            commands.entity(panel).despawn();
        }
        *state = State {
            generation: owner.generation(),
            ..State::at(play.view.satellite_player())
        };
    }
    let foreground = !owner.input_locked() && state.panel.is_some_and(|panel| guard.allows(panel));
    if state.open && foreground && keys.just_pressed(KeyCode::Escape) {
        state.open = false;
    }
    if !state.open {
        if let Some(panel) = state.panel.take() {
            commands.entity(panel).despawn();
        }
        state.rendered = None;
        return;
    }
    // Plain arrows walk; with Alt they move the map, as on the minimap.
    let foreground = foreground && keys.any_pressed([KeyCode::AltLeft, KeyCode::AltRight]);
    let step = 16 / state.scale.max(1);
    if foreground && keys.pressed(KeyCode::ArrowLeft) {
        state.x = state.x.saturating_sub(step);
    }
    if foreground && keys.pressed(KeyCode::ArrowRight) {
        state.x = state.x.saturating_add(step);
    }
    if foreground && keys.pressed(KeyCode::ArrowUp) {
        state.y = state.y.saturating_sub(step);
    }
    if foreground && keys.pressed(KeyCode::ArrowDown) {
        state.y = state.y.saturating_add(step);
    }
    use std::hash::{Hash, Hasher};
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    play.view.satellite_map(|cells, markers| {
        for cell in state.visible_cells(cells) {
            cell.hash(&mut hash);
        }
        for marker in markers
            .iter()
            .filter(|m| state.point(m.x, m.y, m.floor).is_some())
        {
            (
                marker.x,
                marker.y,
                marker.floor,
                &marker.label,
                marker.color,
            )
                .hash(&mut hash);
        }
    });
    play.view.satellite_player().hash(&mut hash);
    let (edited, tree) = window_tree::SATELLITE_MAP.tree(live.as_deref());
    let rendered = (
        state.x,
        state.y,
        state.floor,
        state.scale,
        state.open,
        hash.finish(),
        edited,
    );
    if state.rendered == Some(rendered) {
        return;
    }
    state.rendered = Some(rendered);
    if let Some(panel) = state.panel.take() {
        commands.entity(panel).despawn();
    }
    let built = window_tree::build(&mut commands, &skins, tree);
    let root = built.root;
    commands.entity(root).try_insert((
        GlobalZIndex(20),
        super::GameModal,
        crate::bevy_shell::ui::window_layout::WindowLayer("satellite_map"),
    ));
    commands
        .entity(built.slot("title").entity)
        .try_insert(Text::new(format!(
            "{} {} — {}",
            caption("Satellite — floor", "Mapa z satelity — piętro"),
            state.floor,
            caption("Alt+arrows pan", "Alt+strzałki przesuwają")
        )));
    for &(button, name) in &built.buttons {
        if let Some(action) = action(name) {
            let mut button = commands.entity(button);
            button.try_insert(action).observe(buttons);
            if state.at_end(action) {
                button.try_insert(InteractionDisabled);
            }
        }
    }
    // `State::point` places the cells in exactly this size.
    let canvas = built.slot("map").entity;
    commands.entity(canvas).try_insert((
        Node {
            width: px(480.),
            height: px(360.),
            overflow: Overflow::clip(),
            ..default()
        },
        BackgroundColor(Color::BLACK),
    ));
    play.view.satellite_map(|cells, markers| {
        for (&(floor, x, y), &color) in state.visible_cells(cells) {
            if let Some((left, top)) = state.point(x, y, floor) {
                let cell = commands
                    .spawn((
                        sheet::styled_as(
                            "satellite_map.cell",
                            Node {
                                left: px(left),
                                top: px(top),
                                width: px(state.scale as f32),
                                height: px(state.scale as f32),
                                ..default()
                            },
                        ),
                        BackgroundColor(super::shared::palette_color(color)),
                    ))
                    .id();
                commands.entity(canvas).add_child(cell);
            }
        }
        for marker in markers {
            if let Some((left, top)) = state.point(marker.x, marker.y, marker.floor) {
                spawn_local_marker(
                    &mut commands,
                    canvas,
                    &skins,
                    [left, top],
                    marker.color,
                    &marker.label,
                );
            }
        }
    });
    let own = play.view.satellite_player();
    if let Some((left, top)) = state.point(own.0, own.1, own.2) {
        let player = commands
            .spawn((
                controls::MAP_PLAYER,
                sheet::styled(
                    "satellite_map.player",
                    Node {
                        left: px(left),
                        top: px(top),
                        width: px(state.scale as f32),
                        height: px(state.scale as f32),
                        ..default()
                    },
                ),
            ))
            .with_child(source::text("@", source::font(skins.font.clone(), false)))
            .id();
        commands.entity(canvas).add_child(player);
    }
    state.panel = Some(root);
}

pub(super) fn spawn_local_marker(
    commands: &mut Commands,
    canvas: Entity,
    skins: &Skins,
    [left, top]: [f32; 2],
    id: u8,
    label: &str,
) {
    let row = commands
        .spawn((
            ChildOf(canvas),
            Pickable::IGNORE,
            sheet::styled(
                "satellite_map.marker",
                Node {
                    left: px(left),
                    top: px(top),
                    ..default()
                },
            ),
        ))
        .id();
    let (label, color) = marker_icon(commands, row, id).map_or_else(
        || (format!("■ {label}"), Color::srgb(1., 0., 0.)),
        |color| (label.to_owned(), color),
    );
    commands
        .spawn((
            ChildOf(row),
            source::text(label, source::font(skins.font.clone(), false)),
        ))
        .try_insert(TextColor(color));
}

/// Draws the icon of a local mark, 8 px in both directions, and returns its colour.
pub(super) fn marker_icon(commands: &mut Commands, parent: Entity, id: u8) -> Option<Color> {
    const PIXEL: f32 = 2.;
    let icon = Marker::ICONS.get(usize::from(id))?;
    let color = super::shared::palette_color(icon.palette);
    let preview = commands
        .spawn((
            ChildOf(parent),
            controls::map_mark(id),
            Pickable::IGNORE,
            sheet::styled(
                "satellite_map.icon",
                Node {
                    width: px(4. * PIXEL),
                    height: px(4. * PIXEL),
                    ..default()
                },
            ),
        ))
        .id();
    for (x, y) in icon.pixels() {
        commands.spawn((
            ChildOf(preview),
            controls::BuiltIn,
            Pickable::IGNORE,
            sheet::styled_as(
                "satellite_map.icon.pixel",
                Node {
                    left: px(x as f32 * PIXEL),
                    top: px(y as f32 * PIXEL),
                    width: px(PIXEL),
                    height: px(PIXEL),
                    ..default()
                },
            ),
            BackgroundColor(color),
        ));
    }
    Some(color)
}

#[cfg(test)]
#[test]
fn every_action_of_the_window_file_is_known() {
    for name in window_tree::SATELLITE_MAP.actions {
        assert!(action(name).is_some(), "{name}");
    }
}
