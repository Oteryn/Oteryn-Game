//! The window menu: right-click a window's frame for Zoom and Reset window layout.
use super::{
    WindowId, WindowLayouts,
    stack::{BAND, Tree, shown},
    viewport,
};
use crate::bevy_shell::ui::sheet;
use crate::bevy_shell::{
    game_ui::{GameModal, hud_panes::SidebarWidgets},
    owner::HostOwner,
    ui::Skins,
};
use bevy::{
    picking::{
        events::{PointerClick, PointerPress},
        pointer::PointerButton,
    },
    prelude::*,
    ui_widgets::{Activate, Button, Checkbox, TextInput},
    window::PrimaryWindow,
};
use oteryn_client_ui_bevy as source;

pub const ZOOMS: [(&str, f32); 5] = [
    ("Zoom 75%", 0.75),
    ("Zoom 100%", 1.),
    ("Zoom 125%", 1.25),
    ("Zoom 150%", 1.5),
    ("Zoom 200%", 2.),
];
pub(super) const RESET: &str = "Reset window layout";

/// The open menu, with the number of its rows.
#[derive(Component)]
pub struct WindowMenu(usize);

/// The full-window layer that holds the menu of this window. It takes the press that closes the
/// menu, so the control below stays untouched.
#[derive(Component)]
pub struct MenuLayer(&'static str);

#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub enum Entry {
    Zoom(&'static str, f32),
    Reset(&'static str),
    /// Locks a sidebar window in its place, or frees it again.
    Lock(bool),
}

#[derive(Component)]
struct MenuTarget(&'static str);

/// A press on one of these acts on the control, not on the window behind it.
// Battle rows own secondary clicks through their custom pointer observer.
// They have keyboard focus (TabIndex) but intentionally are not Bevy Buttons.
pub type Controls<'w, 's> = Query<
    'w,
    's,
    (),
    Or<(
        With<Button>,
        With<TextInput>,
        With<Checkbox>,
        With<super::ContentMenu>,
        With<bevy::input_focus::tab_navigation::TabIndex>,
    )>,
>;

const BUTTON_WIDTH: f32 = 120.;
const PADDING: f32 = 4.;
const GAP: f32 = 2.;

fn bounded(at: Vec2, screen: Vec2, rows: usize) -> Vec2 {
    let rows = rows as f32;
    let size = Vec2::new(BUTTON_WIDTH, rows * 20. + (rows - 1.) * GAP) + 2. * PADDING;
    at.clamp(Vec2::ZERO, (screen - size).max(Vec2::ZERO))
}

pub(super) fn fit_open(
    screens: Query<&Window, With<PrimaryWindow>>,
    scale: Option<Res<UiScale>>,
    mut menus: Query<(&mut Node, &WindowMenu)>,
) {
    let Some(screen) = viewport(&screens, scale.as_deref()) else {
        return;
    };
    for (mut node, menu) in &mut menus {
        if let (Val::Px(x), Val::Px(y)) = (node.left, node.top) {
            let at = bounded(Vec2::new(x, y), screen, menu.0);
            if at != Vec2::new(x, y) {
                node.left = px(at.x);
                node.top = px(at.y);
            }
        }
    }
}

/// Right-click on a window outside its controls opens the menu at the pointer.
#[allow(clippy::too_many_arguments)]
pub fn open(
    event: On<PointerClick>,
    mut commands: Commands,
    parents: Query<&ChildOf>,
    ids: Query<&WindowId>,
    depths: Query<&GlobalZIndex>,
    controls: Controls,
    menus: Query<Entity, With<MenuLayer>>,
    skins: Option<Res<Skins>>,
    screens: Query<&Window, With<PrimaryWindow>>,
    scale: Option<Res<UiScale>>,
    layouts: Res<WindowLayouts>,
    widgets: Option<Res<SidebarWidgets>>,
) {
    if event.entity != event.original_event_target() || event.button != PointerButton::Secondary {
        return;
    }
    let Some(skins) = skins else {
        return;
    };
    let mut window = None;
    for entity in std::iter::once(event.entity).chain(parents.iter_ancestors(event.entity)) {
        if controls.contains(entity) {
            return;
        }
        if let Ok(id) = ids.get(entity) {
            window = Some(id.0);
            break;
        }
    }
    let Some(window) = window else {
        return;
    };
    close_all(&mut commands, &menus);
    // A window without a layout of its own keeps its size, so its menu offers no zoom.
    let zooms: &[(&'static str, f32)] = if layouts.0.contains_key(window) {
        &ZOOMS
    } else {
        &[]
    };
    let entries: Vec<Entry> = zooms
        .iter()
        .map(|&(label, zoom)| Entry::Zoom(label, zoom))
        .chain([Entry::Reset(RESET)])
        .chain(widgets.iter().flat_map(|widgets| {
            widgets
                .entries
                .iter()
                .filter(|entry| entry.widget.window_id() == window)
                .map(|entry| Entry::Lock(!entry.locked))
        }))
        .collect();
    let at = event.pointer.position / scale.as_deref().map_or(1., |scale| scale.0);
    let at = viewport(&screens, scale.as_deref())
        .map_or(at, |screen| bounded(at, screen, entries.len()));
    let depth = GlobalZIndex(
        std::iter::once(event.entity)
            .chain(parents.iter_ancestors(event.entity))
            .filter_map(|entity| depths.get(entity).ok().map(|z| z.0))
            .max()
            .unwrap_or(BAND.1)
            .max(BAND.1)
            .saturating_add(1),
    );
    let layer = commands
        .spawn((
            MenuLayer(window),
            GameModal,
            depth,
            sheet::styled(
                "window.menu.layer",
                Node {
                    position_type: PositionType::Absolute,
                    width: percent(100.),
                    height: percent(100.),
                    ..default()
                },
            ),
        ))
        .id();
    let menu = commands
        .spawn((
            WindowMenu(entries.len()),
            ChildOf(layer),
            GlobalZIndex(depth.0.saturating_add(1)),
            source::frame(skins.frame.clone(), [4.; 4]),
            sheet::styled(
                "window.menu",
                Node {
                    position_type: PositionType::Absolute,
                    left: px(at.x),
                    top: px(at.y),
                    padding: px(PADDING).all(),
                    flex_direction: FlexDirection::Column,
                    row_gap: px(GAP),
                    ..default()
                },
            ),
        ))
        .id();
    for entry in entries {
        let label = match entry {
            Entry::Zoom(label, _) => label.replacen(
                "Zoom",
                crate::bevy_shell::gameplay_dialogs::popup::context_caption("Zoom", "Skala"),
                1,
            ),
            Entry::Reset(label) => crate::bevy_shell::gameplay_dialogs::popup::context_caption(
                label,
                "Resetuj układ okien",
            )
            .to_owned(),
            Entry::Lock(true) => crate::bevy_shell::gameplay_dialogs::popup::context_caption(
                "Lock position",
                "Zablokuj położenie",
            )
            .to_owned(),
            Entry::Lock(false) => crate::bevy_shell::gameplay_dialogs::popup::context_caption(
                "Unlock position",
                "Odblokuj położenie",
            )
            .to_owned(),
        };
        let button = commands
            .spawn((
                source::button(skins.buttons.clone(), BUTTON_WIDTH),
                entry,
                MenuTarget(window),
                ChildOf(menu),
            ))
            .observe(choose)
            .id();
        commands.spawn((
            source::button_caption(label, skins.font.clone()),
            ChildOf(button),
        ));
    }
}

#[allow(clippy::too_many_arguments)]
fn choose(
    event: On<Activate>,
    mut commands: Commands,
    entries: Query<(&Entry, &MenuTarget)>,
    menus: Query<Entity, With<MenuLayer>>,
    screens: Query<&Window, With<PrimaryWindow>>,
    scale: Option<Res<UiScale>>,
    owner: Option<NonSend<HostOwner>>,
    mut layouts: ResMut<WindowLayouts>,
    mut baseline: ResMut<super::SavedBaseline>,
    widgets: Option<ResMut<SidebarWidgets>>,
) {
    let Ok((entry, id)) = entries.get(event.entity) else {
        return;
    };
    match *entry {
        Entry::Zoom(_, zoom) => {
            let viewport = viewport(&screens, scale.as_deref()).unwrap_or(Vec2::splat(f32::MAX));
            if let Some(layout) = layouts.0.get_mut(id.0) {
                layout.set_zoom(zoom, viewport);
            }
        }
        Entry::Reset(_) => {
            let path = owner.and_then(|owner| owner.window_layouts_path());
            let result = layouts.reset(path.as_deref());
            baseline.reset_pending = result.is_err();
            if path.is_some() && result.is_ok() {
                baseline.layouts = Some(layouts.clone());
            }
            if let Err(error) = result
                && error.kind() != std::io::ErrorKind::WouldBlock
            {
                leprintln!("Could not save window layout: {error}", error = error);
            }
            commands.trigger(super::LayoutReset);
        }
        Entry::Lock(locked) => {
            if let Some(entry) = widgets.and_then(|widgets| {
                widgets
                    .into_inner()
                    .entries
                    .iter_mut()
                    .find(|entry| entry.widget.window_id() == id.0)
            }) {
                entry.locked = locked;
            }
        }
    }
    close_all(&mut commands, &menus);
}

fn close_all(commands: &mut Commands, menus: &Query<Entity, With<MenuLayer>>) {
    for menu in menus {
        commands.entity(menu).try_despawn();
    }
}

/// Escape, the end of the session and the window that is gone close its menu. Runs after the
/// frame's own Escape handlers, which the open menu still fences.
pub(super) fn close(
    keys: Option<Res<ButtonInput<KeyCode>>>,
    owner: Option<NonSend<HostOwner>>,
    menus: Query<(Entity, &MenuLayer)>,
    windows: Query<(Entity, &WindowId)>,
    tree: Tree,
    mut session: Local<Option<u64>>,
    mut commands: Commands,
) {
    let current = owner
        .filter(|owner| owner.play.is_some())
        .map(|owner| owner.generation());
    let ended = session.is_some() && *session != current;
    *session = current;
    let escape = keys.is_some_and(|keys| keys.just_pressed(KeyCode::Escape));
    for (menu, target) in &menus {
        let open = windows
            .iter()
            .any(|(window, id)| id.0 == target.0 && shown(window, &tree));
        if escape || ended || !open {
            commands.entity(menu).try_despawn();
        }
    }
}

/// A press outside the menu closes it.
pub fn dismiss(
    event: On<PointerPress>,
    mut commands: Commands,
    parents: Query<&ChildOf>,
    menus: Query<(), With<WindowMenu>>,
    layers: Query<Entity, With<MenuLayer>>,
) {
    if event.entity != event.original_event_target() || layers.is_empty() {
        return;
    }
    let inside = std::iter::once(event.entity)
        .chain(parents.iter_ancestors(event.entity))
        .any(|entity| menus.contains(entity));
    if !inside {
        close_all(&mut commands, &layers);
    }
}
