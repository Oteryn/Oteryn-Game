//! An item dropped on a container window beside its slots goes to the nearest slot
//! (`containerWindow.onDrop` in `containers.lua`).
use super::super::hud_panes::{Widget, WidgetFrame, containers::CORPSE};
use super::*;
use bevy::picking::{events::PointerDragDrop, pointer::PointerButton};

// The drop reads the hit window, its slots, the drag and the modifier keys.
#[allow(clippy::too_many_arguments)]
pub(super) fn drop(
    event: On<PointerDragDrop>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    tree: Query<(Option<&ChildOf>, Has<Slot>, Option<&WidgetFrame>)>,
    slots: Query<(&Slot, &UiGlobalTransform)>,
    sources: Query<&Slot>,
    keys: Option<Res<ButtonInput<KeyCode>>>,
    mut ui: ResMut<InventoryUi>,
    mut capture: world_drag::DropCapture,
) {
    if event.entity != event.original_event_target()
        || !guard.allows(event.entity)
        || !capture.matches_pointer(event.pointer.id)
    {
        return;
    }
    let mut entity = event.entity;
    let view = loop {
        let Ok((parent, slot, frame)) = tree.get(entity) else {
            return;
        };
        if slot {
            return;
        }
        if let Some(frame) = frame {
            match frame.0 {
                Widget::Container(view) if view != CORPSE => break view,
                _ => return,
            }
        }
        let Some(parent) = parent else { return };
        entity = parent.parent();
    };
    let point = capture.physical(event.pointer.position);
    let Some(target) = slots
        .iter()
        .filter(
            |(slot, _)| matches!(slot.location, Location::Container { view: at, .. } if at == view),
        )
        .min_by(|(_, a), (_, b)| {
            a.translation
                .distance_squared(point)
                .total_cmp(&b.translation.distance_squared(point))
        })
        .map(|(slot, _)| *slot)
    else {
        return;
    };
    if !capture.window(&event, &owner, target) || event.button != PointerButton::Primary {
        return;
    }
    if let Ok(source) = sources.get(event.dropped) {
        let held = |pair: [KeyCode; 2]| keys.as_ref().is_some_and(|keys| keys.any_pressed(pair));
        let ctrl = held([KeyCode::ControlLeft, KeyCode::ControlRight]);
        let shift = held([KeyCode::ShiftLeft, KeyCode::ShiftRight]);
        actions::drop_slot(*source, target, &owner, &mut ui, ctrl, shift);
        capture.completed();
    }
}
