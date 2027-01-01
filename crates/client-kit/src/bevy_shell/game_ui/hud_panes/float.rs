//! Floating windows: a sidebar module, the minimap or the chat leaves its dock for a window
//! of its own on the shared window layer, which moves it, resizes it from every edge and
//! corner, zooms it, stacks it and lets Escape close only the front one.
use super::{BORDER, SidebarWidgets, Widget, WidgetFrame, battle_lists, close, containers, shown};
use crate::bevy_shell::{
    game_ui::{GameRoot, modal::ModalGuard},
    owner::HostOwner,
    ui::{
        Skins,
        window_layout::{WindowLayer, WindowLayouts, window},
    },
    window_drag::DraggableDialog,
};
use bevy::{
    input::keyboard::KeyboardInput, input_focus::InputFocus, prelude::*, ui_widgets::Activate,
};
use oteryn_client_ui_bevy as source;

pub const CHAT: &str = "chat";
pub const MINIMAP: &str = "minimap";
/// The regions that can float, by window id.
pub(super) const REGIONS: [&str; 2] = [CHAT, MINIMAP];

/// A docked region that can float: where it docks back, and a node hidden while it floats.
#[derive(Component, Clone, Copy, Debug)]
pub struct Floatable {
    pub id: &'static str,
    pub home: Entity,
    pub index: usize,
    pub companion: Option<Entity>,
}
/// The window that holds one floating module or region.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct FloatRoot(pub &'static str);
/// A button that floats or docks a region.
#[derive(Component, Clone, Copy, Debug)]
pub struct FloatToggle(pub &'static str);
/// The docked sizing a floating node gives up to fill its window.
#[derive(Component, Clone, Copy)]
pub struct Docked {
    flex_grow: f32,
    flex_shrink: f32,
    max_height: Val,
}

impl SidebarWidgets {
    pub fn region_floats(&self, id: &str) -> bool {
        self.floating.contains(&id)
    }
    /// Floats a docked region or docks a floating one.
    pub fn toggle_region(&mut self, id: &str) {
        if let Some(index) = self.floating.iter().position(|floating| *floating == id) {
            self.floating.remove(index);
        } else if let Some(id) = REGIONS.into_iter().find(|region| *region == id) {
            self.floating.push(id);
        }
    }
}

pub fn toggle(
    event: On<Activate>,
    toggles: Query<&FloatToggle>,
    guard: ModalGuard,
    mut state: ResMut<SidebarWidgets>,
) {
    if let Ok(toggle) = toggles.get(event.entity)
        && guard.allows(event.entity)
    {
        state.toggle_region(toggle.0);
    }
}

// Give each module its own initial title-bar position. The window layer
// applies drag offsets and clamps the result to the logical screen.
pub(super) fn default_origin(id: &str) -> Vec2 {
    if let Some(index) = containers::index(id) {
        return Vec2::new(752., 80. + f32::from(index) * 20.);
    }
    // Below the seventeen containers.
    if let Some(list) = battle_lists::index(id) {
        return Vec2::new(752., 400. + f32::from(list) * 20.);
    }
    let (column, row) = match id {
        "module.analytics_selector" => (0., 0.),
        "module.skills" => (1., 0.),
        "module.vip" => (2., 0.),
        "module.battle_list" => (1., 1.),
        "module.containers" => (2., 1.),
        MINIMAP => (0., 1.5),
        CHAT => (0., 2.),
        _ => (0., 0.),
    };
    Vec2::new(200. + column * 184., 80. + row * 240.)
}

#[test]
fn floating_sidebar_titles_do_not_share_the_initial_position() {
    let mut ids = Widget::ALL
        .iter()
        .map(|w| w.window_id())
        .collect::<Vec<_>>();
    ids.extend(REGIONS);
    for (i, id) in ids.iter().enumerate() {
        for other in &ids[..i] {
            let delta = (default_origin(id) - default_origin(other)).abs();
            assert!(delta.x >= 176. || delta.y >= 19., "{id} overlaps {other}");
        }
    }
}

fn spawn_root(commands: &mut Commands, skins: &Skins, parent: Entity, id: &'static str) -> Entity {
    // Sidebar modules already bring a MiniWindow with its own frame.
    let region = REGIONS.contains(&id);
    let mut root = commands.spawn((
        FloatRoot(id),
        Name::new(format!("window.{id}")),
        WindowLayer(id),
        DraggableDialog,
        window(
            id,
            Node {
                position_type: PositionType::Absolute,
                left: px(default_origin(id).x),
                top: px(default_origin(id).y),
                padding: UiRect::all(px(if region { BORDER } else { 0. })),
                flex_direction: FlexDirection::Column,
                display: Display::None,
                ..default()
            },
        ),
        ChildOf(parent),
    ));
    if region {
        root.try_insert(source::frame(skins.frame.clone(), [BORDER; 4]));
    }
    root.id()
}

/// A window id, its content node, whether it should float, and for a region its home.
type Content = (
    &'static str,
    Entity,
    bool,
    Option<(Floatable, Option<Docked>)>,
);

/// Moves each floating module or region into its window and each docked one back home.
#[allow(clippy::too_many_arguments)]
pub(super) fn project(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    (state, panes): (Res<SidebarWidgets>, Option<Res<containers::ContainerPanes>>),
    skins: Option<Res<Skins>>,
    game: Query<Entity, With<GameRoot>>,
    mut roots: Local<Vec<(&'static str, Entity, bool)>>,
    regions: Query<(Entity, &Floatable, Option<&Docked>)>,
    frames: Query<(Entity, &WidgetFrame)>,
    (parents, siblings): (Query<&ChildOf>, Query<&Children>),
    mut nodes: Query<&mut Node>,
    layouts: Option<ResMut<WindowLayouts>>,
    draggable: Query<(), With<DraggableDialog>>,
) {
    roots.retain(|(_, root, _)| nodes.contains(*root));
    let mut moved = false;
    let mut contents: Vec<Content> = Vec::new();
    for (entity, region, docked) in &regions {
        let wanted = state.region_floats(region.id);
        contents.push((region.id, entity, wanted, Some((*region, docked.copied()))));
    }
    for (entity, frame) in &frames {
        let wanted = state.entry(frame.0).is_some_and(|entry| entry.floating)
            && shown(&owner, &state, panes.as_deref(), frame.0);
        contents.push((frame.0.window_id(), entity, wanted, None));
    }
    for (id, content, wanted, region) in contents {
        let root = roots
            .iter()
            .find(|(root_id, ..)| *root_id == id)
            .map(|(_, root, _)| *root);
        let root = match (root, wanted, skins.as_deref(), game.iter().next()) {
            (Some(root), _, _, _) => root,
            (None, true, Some(skins), Some(parent)) => {
                let root = spawn_root(&mut commands, skins, parent, id);
                roots.push((id, root, false));
                continue;
            }
            _ => continue,
        };
        let locked = if id == CHAT {
            owner.settings.preferences.chat_drag_locked
        } else {
            state
                .entries
                .iter()
                .any(|entry| entry.locked && entry.widget.window_id() == id)
        };
        if locked && draggable.contains(root) {
            commands.entity(root).try_remove::<DraggableDialog>();
        } else if !locked && !draggable.contains(root) {
            commands.entity(root).try_insert(DraggableDialog);
        }
        let parent = parents.get(content).ok().map(ChildOf::parent);
        // Content that left its window since the last frame moved once.
        let inside = parent == Some(root);
        if let Some((.., was_inside)) = roots.iter_mut().find(|(root_id, ..)| *root_id == id) {
            moved |= *was_inside && !inside;
            *was_inside = inside;
        }
        let visible = wanted
            && nodes
                .get(content)
                .is_ok_and(|node| node.display != Display::None);
        if let Ok(mut node) = nodes.get_mut(root) {
            let display = if visible {
                Display::Flex
            } else {
                Display::None
            };
            if node.display != display {
                node.display = display;
            }
        }
        if wanted && parent != Some(root) {
            moved = true;
            commands.entity(content).try_insert(ChildOf(root));
            if let Some((region, None)) = region
                && let Ok(mut node) = nodes.get_mut(content)
            {
                // Other parts of the panel may have joined its home since the start.
                let index = siblings
                    .get(region.home)
                    .ok()
                    .and_then(|all| all.iter().position(|part| part == content))
                    .unwrap_or(region.index);
                commands
                    .entity(content)
                    .try_insert(Floatable { index, ..region });
                commands.entity(content).try_insert(Docked {
                    flex_grow: node.flex_grow,
                    flex_shrink: node.flex_shrink,
                    max_height: node.max_height,
                });
                node.flex_grow = 1.;
                node.flex_shrink = 1.;
                node.max_height = Val::Auto;
                if let Some(companion) = region.companion
                    && let Ok(mut node) = nodes.get_mut(companion)
                {
                    node.display = Display::None;
                }
            }
        } else if !wanted && inside {
            // A module docks back through its pane; a region returns to its place.
            let Some((region, docked)) = region else {
                continue;
            };
            moved = true;
            commands
                .entity(region.home)
                .insert_children(region.index, &[content]);
            if let Some(docked) = docked
                && let Ok(mut node) = nodes.get_mut(content)
            {
                node.flex_grow = docked.flex_grow;
                node.flex_shrink = docked.flex_shrink;
                node.max_height = docked.max_height;
                commands.entity(content).remove::<Docked>();
            }
            if let Some(companion) = region.companion
                && let Ok(mut node) = nodes.get_mut(companion)
            {
                node.display = Display::Flex;
            }
        }
    }
    // Zoomed nodes and text re-read their window's zoom after a move.
    if moved && let Some(mut layouts) = layouts {
        layouts.set_changed();
    }
}

/// Escape closes only the front window, and only when it is a floating one: a module closes,
/// a region and an added battle list dock back.
pub(super) fn escape(
    mut events: MessageReader<KeyboardInput>,
    roots: Query<&FloatRoot>,
    guard: ModalGuard,
    focus: Option<Res<InputFocus>>,
    mut owner: NonSendMut<HostOwner>,
    mut state: ResMut<SidebarWidgets>,
) {
    for event in events.read() {
        if event.key_code != KeyCode::Escape
            || event.state != bevy::input::ButtonState::Pressed
            || event.repeat
        {
            continue;
        }
        let Some(root) = guard
            .float_takes_escape(focus.as_deref().and_then(InputFocus::get))
            .and_then(|front| roots.get(front).ok())
        else {
            continue;
        };
        match Widget::ALL
            .into_iter()
            .find(|widget| widget.window_id() == root.0)
        {
            // Closing an added battle list loses its settings, so Escape only docks it back.
            Some(widget @ Widget::BattleExtra(_)) => {
                if let Some(entry) = state.entry_mut(widget) {
                    entry.floating = false;
                }
            }
            Some(widget) => close(&mut owner, &mut state, widget),
            None => state.toggle_region(root.0),
        }
    }
}
