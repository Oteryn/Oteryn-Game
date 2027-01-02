//! A docked window under the pointer while its title is dragged (`UIMiniWindow:onDragEnter` and
//! `onDragMove`): it leaves its column, follows the mouse over everything and opens a gap of its
//! own height where it would be dropped.
use super::*;
use bevy::{ecs::system::SystemParam, ui::OverrideClip};

/// The window in the player's hand.
#[derive(Component, Clone, Copy)]
pub(super) struct Carried {
    pub widget: Widget,
    /// Its upper left corner when the pointer pressed the title.
    pub origin: Vec2,
    height: f32,
}

type Pane = (
    Entity,
    &'static ComputedNode,
    &'static UiGlobalTransform,
    Option<&'static ScrollPosition>,
);

/// Where the docked windows and the columns are, in interface pixels.
#[derive(SystemParam)]
pub struct Layout<'w, 's> {
    sidebar: Option<Res<'w, super::super::Sidebar>>,
    scale: Res<'w, UiScale>,
    panes: Query<'w, 's, Pane, With<WidgetPane>>,
    frames: Query<
        'w,
        's,
        (
            Entity,
            &'static WidgetFrame,
            &'static ChildOf,
            &'static ComputedNode,
            &'static UiGlobalTransform,
        ),
    >,
}

fn area(node: &ComputedNode, transform: &UiGlobalTransform) -> Rect {
    let factor = node.inverse_scale_factor;
    Rect::from_center_size(transform.translation * factor, node.size() * factor)
}

impl Layout<'_, '_> {
    /// A window point of the pointer.
    pub(super) fn logical(&self, at: Vec2) -> Vec2 {
        at / self.scale.0
    }

    /// The column under the pointer and the window that the dropped one goes before.
    pub fn place(
        &self,
        state: &SidebarWidgets,
        widget: Widget,
        at: Vec2,
    ) -> Option<(Entity, Dock, Option<Widget>)> {
        let sidebar = self.sidebar.as_deref()?;
        let at = self.logical(at);
        let pane = self
            .panes
            .iter()
            .find(|(_, node, transform, _)| area(node, transform).contains(at))
            .map(|(entity, ..)| entity)?;
        let dock = if pane == sidebar.left_widgets {
            Dock::Left
        } else if pane == sidebar.left_inner_widgets {
            Dock::LeftInner
        } else if pane == sidebar.extra_widgets {
            Dock::Extra
        } else {
            Dock::Right
        };
        let before = state
            .entries
            .iter()
            .filter(|entry| entry.dock == dock && entry.widget != widget)
            .find(|entry| {
                self.frames
                    .iter()
                    .any(|(_, frame, parent, node, transform)| {
                        frame.0 == entry.widget
                            && parent.parent() == pane
                            && area(node, transform).center().y > at.y
                    })
            })
            .map(|entry| entry.widget);
        Some((pane, dock, before))
    }
}

pub(super) fn lift(commands: &mut Commands, layout: &Layout, widget: Widget) {
    let Some((entity, .., node, transform)) = layout
        .frames
        .iter()
        .find(|(_, frame, ..)| frame.0 == widget)
    else {
        return;
    };
    let area = area(node, transform);
    commands.entity(entity).try_insert((
        Carried {
            widget,
            origin: area.min,
            height: area.height(),
        },
        OverrideClip,
        GlobalZIndex(CARRIED),
    ));
}

/// Over the side columns, the map and the floating windows, under menus and tooltips.
const CARRIED: i32 = 90;

pub(super) fn follow(
    event: On<PointerDrag>,
    bars: Query<&TitleBar>,
    carried: Query<(&Carried, &ChildOf)>,
    layout: Layout,
    state: Res<SidebarWidgets>,
    mut nodes: Query<(&WidgetFrame, &mut Node)>,
) {
    let Ok(bar) = bars.get(event.entity) else {
        return;
    };
    if bar.pointer != Some(event.pointer.id) || event.button != PointerButton::Primary {
        return;
    }
    let Some((held, home)) = carried.iter().find(|(held, _)| held.widget == bar.widget) else {
        return;
    };
    let at = event.pointer.location().position;
    let Ok((_, node, transform, scroll)) = layout.panes.get(home.parent()) else {
        return;
    };
    let corner = held.origin + layout.logical(event.distance) - area(node, transform).min
        + scroll.map_or(Vec2::ZERO, |scroll| scroll.0);
    let before = layout
        .place(&state, held.widget, at)
        .and_then(|(.., before)| before);
    for (frame, mut node) in &mut nodes {
        if frame.0 == held.widget {
            node.position_type = PositionType::Absolute;
            node.left = px(corner.x);
            node.top = px(corner.y);
            continue;
        }
        let gap = if before == Some(frame.0) {
            px(held.height)
        } else {
            px(0.)
        };
        if node.margin.top != gap {
            node.margin.top = gap;
        }
    }
}

/// Closes the gap and gives the window back to its column.
pub(super) fn put_down(
    commands: &mut Commands,
    held: Option<Entity>,
    nodes: &mut Query<&mut Node, With<WidgetFrame>>,
) {
    let Some(held) = held else {
        return;
    };
    for mut node in &mut *nodes {
        if node.margin.top != px(0.) {
            node.margin.top = px(0.);
        }
    }
    if let Ok(mut node) = nodes.get_mut(held) {
        node.position_type = PositionType::Relative;
        node.left = Val::Auto;
        node.top = Val::Auto;
    }
    commands
        .entity(held)
        .try_remove::<(Carried, OverrideClip, GlobalZIndex)>();
}
