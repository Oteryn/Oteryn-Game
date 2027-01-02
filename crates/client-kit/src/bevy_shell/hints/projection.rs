use super::super::game_ui::{GameRegions, modal::ModalGuard, viewport::WorldViewport};
use super::*;
use bevy::{
    ecs::system::SystemParam, picking::hover::Hovered, text::EditableText, window::CursorIcon,
    window::PrimaryWindow,
};
use oteryn_client_domain::world::CELL_PX;
use std::time::{Duration, Instant};

pub fn track_inputs(
    mut commands: Commands,
    fields: Query<Entity, (Added<EditableText>, Without<Hovered>)>,
) {
    for entity in &fields {
        // The field belongs to another window's projection, which may despawn it (a rebuild or
        // a close) in the same command flush; a field that no longer exists needs no tracker.
        commands.entity(entity).try_insert(Hovered::default());
    }
}

/// The tallest tooltip: an action button with its spell, formula, mana and key.
const MAX_HEIGHT: f32 = 160.;

#[derive(SystemParam)]
pub(super) struct Sources<'w, 's> {
    owner: NonSend<'w, HostOwner>,
    viewport: Res<'w, WorldViewport>,
    regions: Res<'w, GameRegions>,
    guard: ModalGuard<'w, 's>,
    pick: Option<Res<'w, crate::bevy_shell::game_ui::LootPick>>,
    windows: Query<'w, 's, (Entity, &'static Window), With<PrimaryWindow>>,
    hovered: Query<
        'w,
        's,
        (
            Entity,
            &'static Hovered,
            Has<EditableText>,
            Option<&'static Hint>,
        ),
    >,
    always: Query<'w, 's, (), With<HintAlways>>,
    grips: Query<
        'w,
        's,
        (
            &'static Hovered,
            &'static crate::bevy_shell::ui::window_layout::ResizeCursor,
        ),
    >,
    parents: Query<'w, 's, &'static ChildOf>,
    time: Res<'w, Time<Real>>,
    keys: Option<Res<'w, ButtonInput<KeyCode>>>,
}
/// A window part under the pointer, as a target of the shared hover timing.
fn part_target(part: Entity, label: &str) -> crate::play::TooltipTarget {
    let mut identity = [0; 16];
    identity[..8].copy_from_slice(&part.to_bits().to_le_bytes());
    crate::play::TooltipTarget {
        entity: oteryn_session::EntityRef {
            identity,
            generation: 0,
        },
        label: label.to_owned(),
    }
}

// The read-only modal tree and the mutable tooltip nodes run in separate systems.
pub(super) fn resolve(sources: Sources, mut state: ResMut<HintState>) {
    let scope = sources
        .owner
        .play
        .as_ref()
        .map(|_| sources.owner.generation());
    if state.generation != scope {
        state.hover = HoverTooltip::default();
        state.generation = scope;
    }
    state.pointer = None;
    state.crosshair = None;
    state.highlight = None;
    state.cursor = SystemCursorIcon::Default;
    state.action = None;
    let mut target = None;
    let mut over_text = false;
    if let Ok((_, window)) = sources.windows.single()
        && window.focused
    {
        let mut over_ui = false;
        for (entity, hovered, text, hint) in &sources.hovered {
            if !hovered.get() || !sources.guard.allows(entity) {
                continue;
            }
            if let Some(hint) = hint
                && !hint.0.is_empty()
                && (sources.owner.settings.preferences.tooltips_enabled
                    || sources.always.contains(entity))
                && let Some(pointer) = window.physical_cursor_position()
            {
                state.pointer = Some(pointer);
                target = Some(part_target(entity, &hint.0));
                // A part drawn over the map hides the creature below it.
                over_ui = true;
            }
            over_text |= text;
            let world = sources.regions.world;
            let map_branch = entity == world
                || sources
                    .parents
                    .iter_ancestors::<ChildOf>(entity)
                    .any(|parent| parent == world)
                || sources
                    .parents
                    .iter_ancestors::<ChildOf>(world)
                    .any(|parent| parent == entity);
            over_ui |= !map_branch;
        }
        if over_text {
            state.cursor = SystemCursorIcon::Text;
        }
        if let Some((_, grip)) = sources.grips.iter().find(|(hovered, _)| hovered.get()) {
            state.cursor = grip.0;
        }
        if !over_ui
            && !over_text
            && !sources.owner.modal_active()
            && sources.guard.allows(sources.regions.world)
            && let (Some(play), Some(pointer)) =
                (&sources.owner.play, window.physical_cursor_position())
        {
            let (width, height) = play.view.scene().view().viewport_px();
            if let Some(point) = sources
                .viewport
                .scene_point(pointer, UVec2::new(width, height))
            {
                state.pointer = Some(pointer);
                if let Some(tile) = play.view.click_tile(point.x.into(), point.y.into()) {
                    let preferences = &sources.owner.settings.preferences;
                    let scene = play.view.scene();
                    let camera = play.view.drawn_camera().unwrap_or_default();
                    let map = pointer - point;
                    if preferences.cursor_crosshair {
                        let corner = scene.view().tile_to_screen(tile);
                        state.crosshair = Some(marks::Crosshair {
                            corner: map + Vec2::from_array(corner) + Vec2::from_array(camera),
                            side: scene.view().tile_px() as f32,
                            style: preferences.crosshair_style,
                        });
                    }
                    if preferences.highlight_mouse_target {
                        state.highlight = scene.hovered(tile).map(|thing| marks::Highlight {
                            // The player stays in place while the map slides.
                            corner: map
                                + Vec2::from_array(thing.corner)
                                + Vec2::from_array(if thing.own { [0.; 2] } else { camera }),
                            zoom: scene.view().tile_px() as f32 / CELL_PX as f32,
                            draws: thing.draws,
                        });
                    }
                }
                state.cursor = if play.link.lens_active() {
                    SystemCursorIcon::Help
                } else {
                    SystemCursorIcon::Default
                };
                // A held modifier gives the click another meaning.
                let plain = !sources.keys.as_ref().is_some_and(|keys| {
                    keys.any_pressed([
                        KeyCode::ShiftLeft,
                        KeyCode::ShiftRight,
                        KeyCode::ControlLeft,
                        KeyCode::ControlRight,
                        KeyCode::AltLeft,
                        KeyCode::AltRight,
                        KeyCode::SuperLeft,
                        KeyCode::SuperRight,
                    ])
                });
                state.action = play
                    .view
                    .click_tile(point.x.into(), point.y.into())
                    .filter(|_| plain && state.cursor == SystemCursorIcon::Default)
                    .and_then(|tile| {
                        let scheme = sources.owner.settings.preferences.controls.scheme;
                        play.view.pointer_action(tile, &play.link, scheme)
                    });
                if sources.owner.settings.preferences.tooltips_enabled {
                    target = play.view.tooltip_target([point.x, point.y]);
                }
            }
        }
    }
    // `uiitem.lua` and `uigamemap.lua` push the target cursor for the whole of an item drag.
    let dragging = sources
        .owner
        .play
        .as_ref()
        .is_some_and(|play| play.link.item_movement().dragged.is_some());
    // OTClient sets the system's text cursor over a field at any time; its own text cursor gives
    // way to the crosshair (`uitextedit.cpp`, `onHoverChange`).
    let text_cursor = over_text && sources.owner.settings.preferences.system_cursor;
    let choosing = sources.pick.as_ref().is_some_and(|pick| pick.active());
    if dragging
        || choosing
        || !text_cursor
            && sources
                .owner
                .play
                .as_ref()
                .is_some_and(|play| play.link.use_with_armed())
    {
        state.cursor = SystemCursorIcon::Crosshair;
    }
    let now = sources.time.last_update().unwrap_or_else(Instant::now);
    let delay = Duration::from_millis(u64::from(
        sources.owner.settings.preferences.tooltip_delay_ms,
    ));
    let label = state.hover.update(target, now, delay).map(str::to_owned);
    state.fresh = label != state.label;
    state.label = label;
}

pub fn present(
    mut commands: Commands,
    state: Res<HintState>,
    scale: Res<UiScale>,
    windows: Query<(Entity, &Window, Option<&CursorIcon>), With<PrimaryWindow>>,
    mut roots: Query<(&mut Node, &ComputedNode), With<HintRoot>>,
    mut labels: Query<&mut Text, With<HintText>>,
) {
    let Ok((entity, window, current)) = windows.single() else {
        return;
    };
    let cursor = CursorIcon::System(state.cursor);
    if current != Some(&cursor) {
        commands.entity(entity).insert(cursor);
    }
    let total = window.scale_factor() * scale.0;
    let window_size = Vec2::new(
        window.physical_width() as f32,
        window.physical_height() as f32,
    );
    for (mut node, computed) in &mut roots {
        let display = if state.label.is_some() {
            Display::Flex
        } else {
            Display::None
        };
        if node.display != display {
            node.display = display;
        }
        let max_width = px((window_size.x / total - 8.).clamp(1., 400.));
        if node.max_width != max_width {
            node.max_width = max_width;
        }
        let max_height = px((window_size.y / total - 8.).clamp(1., MAX_HEIGHT));
        if node.max_height != max_height {
            node.max_height = max_height;
        }
        if let Some(point) = state.pointer {
            // A fresh label may grow. Its explicit maximum is a safe first-layout bound.
            let bound = if state.fresh || computed.size().min_element() <= 0. {
                Vec2::new(
                    (window_size.x / total - 8.).clamp(1., 400.),
                    (window_size.y / total - 8.).clamp(1., MAX_HEIGHT),
                ) * total
            } else {
                computed.size()
            };
            place(&mut node, point, window_size, (bound, state.fresh), total);
        }
    }
    for mut text in &mut labels {
        let label = state.label.as_deref().unwrap_or("");
        if text.0 != label {
            text.0 = label.to_owned();
        }
    }
}
/// `moveToolTip` of OTClient's `tooltip.lua`: a label without room on the right or below stands
/// on the other side of the pointer. `size` also tells whether it is only the bound of a label
/// that is not measured yet; that one keeps its side.
fn place(
    node: &mut Mut<Node>,
    pointer: Vec2,
    window: Vec2,
    (size, bound): (Vec2, bool),
    scale: f32,
) {
    let mut point = pointer + Vec2::new(16., 24.) * scale;
    if !bound {
        let other = pointer - size - Vec2::splat(3. * scale);
        if point.x + size.x > window.x {
            point.x = other.x;
        }
        if point.y + size.y > window.y {
            point.y = other.y;
        }
    }
    let point = point.max(Vec2::ZERO).min((window - size).max(Vec2::ZERO));
    let left = px(point.x / scale);
    if node.left != left {
        node.left = left;
    }
    let top = px(point.y / scale);
    if node.top != top {
        node.top = top;
    }
}
pub(super) fn clamp(
    state: Res<HintState>,
    scale: Res<UiScale>,
    windows: Query<&Window, With<PrimaryWindow>>,
    mut roots: Query<(&mut Node, &ComputedNode), With<HintRoot>>,
) {
    let (Ok(window), Some(pointer)) = (windows.single(), state.pointer) else {
        return;
    };
    for (mut node, computed) in &mut roots {
        if node.display != Display::None && computed.size().min_element() > 0. {
            place(
                &mut node,
                pointer,
                Vec2::new(
                    window.physical_width() as f32,
                    window.physical_height() as f32,
                ),
                (computed.size(), false),
                window.scale_factor() * scale.0,
            );
        }
    }
}
