//! Sidebar widget pane dragging and resizing.
use super::*;

pub(super) fn move_start(
    mut event: On<PointerDragStart>,
    mut commands: Commands,
    mut bars: Query<&mut TitleBar>,
    layout: carry::Layout,
    state: Res<SidebarWidgets>,
    guard: ModalGuard,
) {
    if event.button != PointerButton::Primary || !guard.allows(event.entity) {
        return;
    }
    if let Ok(mut bar) = bars.get_mut(event.entity) {
        if state.entry(bar.widget).is_some_and(|entry| entry.locked) {
            event.propagate(false);
            return;
        }
        bar.pointer = Some(event.pointer.id);
        // A floating module's title also moves its window; a drop on a pane docks it.
        if !state.entry(bar.widget).is_some_and(|entry| entry.floating) {
            event.propagate(false);
            carry::lift(&mut commands, &layout, bar.widget);
        }
    }
}

/// A dropped widget goes into the widget pane under the pointer, before the first widget whose
/// middle lies below it. Dropped anywhere else it floats there, as in OTClient.
// Bevy injects the independent ECS queries and resources a drop needs.
#[allow(clippy::too_many_arguments)]
pub(super) fn move_end(
    event: On<PointerDragEnd>,
    mut commands: Commands,
    mut bars: Query<&mut TitleBar>,
    // The guard reads the nodes that the drop writes.
    mut nodes: ParamSet<(ModalGuard, Query<&mut Node, With<WidgetFrame>>)>,
    layout: carry::Layout,
    carried: Query<(Entity, &carry::Carried)>,
    mut state: ResMut<SidebarWidgets>,
    mut layouts: Option<ResMut<WindowLayouts>>,
) {
    let Ok(mut bar) = bars.get_mut(event.entity) else {
        return;
    };
    if bar.pointer != Some(event.pointer.id) || event.button != PointerButton::Primary {
        return;
    }
    bar.pointer = None;
    let at = event.pointer.location().position;
    let place = layout.place(&state, bar.widget, at);
    let held = carried
        .iter()
        .find(|(_, carried)| carried.widget == bar.widget)
        .map(|(entity, carried)| (entity, carried.origin));
    let allowed = nodes.p0().allows(event.entity);
    let held_entity = held.map(|(entity, _)| entity);
    carry::put_down(&mut commands, held_entity, &mut nodes.p1());
    if !allowed {
        return;
    }
    if let Some((_, dock, before)) = place {
        state.place(bar.widget, dock, before);
    } else if let Some((_, origin)) = held {
        let corner = origin + layout.logical(event.distance);
        if let Some(entry) = layouts
            .as_deref_mut()
            .and_then(|layouts| layouts.0.get_mut(bar.widget.window_id()))
        {
            entry.offset = corner - float::default_origin(bar.widget.window_id());
        }
        if let Some(entry) = state.entry_mut(bar.widget) {
            entry.floating = true;
        }
    }
}

impl Widget {
    /// The least and the greatest content height a player can drag to
    /// (`setContentMinimumHeight` and `setContentMaximumHeight`): the skills end with their last
    /// row.
    pub(super) fn limits(self, content: Option<f32>) -> (f32, f32) {
        let low = match self {
            Self::BattleList | Self::BattleExtra(_) | Self::Skills => 80.,
            Self::Containers | Self::Container(_) | Self::Vip | Self::AnalyticsSelector => {
                MIN_CONTENT
            }
        };
        let high = match (self, content) {
            (Self::Skills, Some(content)) if content > 0. => content.clamp(low, MAX_CONTENT),
            _ => MAX_CONTENT,
        };
        (low, high)
    }
}

pub(super) fn resize_start(
    mut event: On<PointerDragStart>,
    mut handles: Query<&mut Resize>,
    bodies: Query<(&Body, &ComputedNode)>,
    layouts: Option<Res<WindowLayouts>>,
    guard: ModalGuard,
) {
    if event.button != PointerButton::Primary || !guard.allows(event.entity) {
        return;
    }
    let Ok(mut handle) = handles.get_mut(event.entity) else {
        return;
    };
    let widget = handle.widget;
    let Some(height) = bodies
        .iter()
        .find(|(body, _)| body.0 == widget)
        .map(|(_, node)| node.size().y * node.inverse_scale_factor)
        .map(|height| height / dock::zoom(layouts.as_deref(), widget))
        .filter(|height| height.is_finite())
    else {
        return;
    };
    handle.gesture = Some((event.pointer.id, height));
    event.propagate(false);
}

pub fn resize(
    mut event: On<PointerDrag>,
    handles: Query<&Resize>,
    bodies: Query<(&Body, &ComputedNode)>,
    scale: Res<UiScale>,
    layouts: Option<Res<WindowLayouts>>,
    panes: Option<Res<ContainerPanes>>,
    mut state: ResMut<SidebarWidgets>,
) {
    let Ok(handle) = handles.get(event.entity) else {
        return;
    };
    let Some((pointer, start)) = handle.gesture else {
        return;
    };
    if pointer != event.pointer.id
        || event.button != PointerButton::Primary
        || !event.distance.is_finite()
        || !scale.0.is_finite()
        || scale.0 <= 0.
    {
        return;
    }
    if let Some(entry) = state.entry_mut(handle.widget) {
        let zoom = dock::zoom(layouts.as_deref(), handle.widget);
        let (low, high) = if matches!(handle.widget, Widget::Container(_)) {
            handle.widget.range(panes.as_deref())
        } else {
            let content = bodies
                .iter()
                .find(|(body, _)| body.0 == handle.widget)
                .map(|(_, node)| node.content_size().y * node.inverse_scale_factor / zoom);
            handle.widget.limits(content)
        };
        entry.height = Some((start + event.distance.y / (scale.0 * zoom)).clamp(low, high));
    }
    event.propagate(false);
}

pub(super) fn resize_end(event: On<PointerDragEnd>, mut handles: Query<&mut Resize>) {
    if event.button == PointerButton::Primary
        && let Ok(mut handle) = handles.get_mut(event.entity)
        && handle
            .gesture
            .is_some_and(|(pointer, _)| pointer == event.pointer.id)
    {
        handle.gesture = None;
    }
}

pub(super) fn cancel(
    event: On<PointerCancel>,
    mut commands: Commands,
    carried: Query<(Entity, &carry::Carried)>,
    mut nodes: Query<&mut Node, With<WidgetFrame>>,
    mut handles: Query<&mut Resize>,
    mut bars: Query<&mut TitleBar>,
) {
    for mut handle in &mut handles {
        if handle
            .gesture
            .is_some_and(|(pointer, _)| pointer == event.pointer.id)
        {
            handle.gesture = None;
        }
    }
    for mut bar in &mut bars {
        if bar.pointer == Some(event.pointer.id) {
            bar.pointer = None;
            let held = carried
                .iter()
                .find(|(_, carried)| carried.widget == bar.widget)
                .map(|(entity, _)| entity);
            carry::put_down(&mut commands, held, &mut nodes);
        }
    }
}
