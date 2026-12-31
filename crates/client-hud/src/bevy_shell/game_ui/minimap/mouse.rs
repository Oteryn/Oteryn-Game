//! Pointer gestures share the camera and marker state used by the minimap projection.
use super::*;
use bevy::picking::{
    events::{PointerDrag, PointerDragEnd, PointerScroll},
    pointer::PointerButton,
};

#[derive(Component, Default)]
pub struct DragState {
    remainder: Vec2,
    dragged: bool,
}
pub fn press(
    event: On<bevy::picking::events::PointerPress>,
    mut nodes: Query<&mut DragState>,
    mut owner: NonSendMut<HostOwner>,
) {
    // Another button pressed during a pan leaves it a pan, so its release walks nowhere.
    if button_role(&owner, event.button) == PointerButton::Primary
        && let Ok(mut state) = nodes.get_mut(event.entity)
    {
        *state = DragState::default();
        hold(&mut owner, false);
    }
}
fn hold(owner: &mut HostOwner, dragging: bool) {
    if let Some(play) = &mut owner.play {
        play.view.set_minimap_dragging(dragging);
    }
}
pub(super) fn drag_end(event: On<PointerDragEnd>, mut owner: NonSendMut<HostOwner>) {
    if button_role(&owner, event.button) == PointerButton::Primary {
        hold(&mut owner, false);
    }
}
pub fn cancel(_: On<bevy::picking::events::PointerCancel>, mut owner: NonSendMut<HostOwner>) {
    hold(&mut owner, false);
}
pub(super) fn drag(
    event: On<PointerDrag>,
    windows: Query<&Window>,
    mut nodes: Query<(&MiniImage, &mut DragState, &ComputedNode)>,
    mut owner: NonSendMut<HostOwner>,
    guard: super::super::modal::ModalGuard,
) {
    if owner.modal_active()
        || !guard.allows(event.entity)
        || button_role(&owner, event.button) != PointerButton::Primary
    {
        return;
    }
    let Ok((image, mut state, computed)) = nodes.get_mut(event.entity) else {
        return;
    };
    if image.0 != owner.generation() {
        return;
    }
    let Some(play) = &mut owner.play else {
        return;
    };
    if play.view.gameplay_input_blocked(&play.link) {
        return;
    }
    state.dragged = true;
    play.view.set_minimap_dragging(true);
    use bevy::ecs::entity::ContainsEntity;
    let dpi = match &event.pointer.target {
        bevy::camera::NormalizedRenderTarget::Window(window) => windows
            .get(window.entity())
            .map_or(1., Window::scale_factor),
        _ => 1.,
    };
    let size = computed.size() / dpi;
    let scale = if size.x > 0. && size.y > 0. {
        size / SIZE.as_vec2()
    } else {
        Vec2::ONE
    };
    // The map follows the pointer at every zoom.
    let zoom = play.view.minimap_camera().3;
    let tiles_per_px = zoom.max(1) as f32 / oteryn_client_ui::minimap::tile_px(zoom) as f32;
    state.remainder -= event.delta / scale * tiles_per_px;
    let delta = state.remainder.trunc();
    state.remainder -= delta;
    let _ = play
        .view
        .navigate_minimap(crate::play::MinimapNavigation::Shift(
            delta.x as i32,
            delta.y as i32,
        ));
}
pub fn scroll(
    mut event: On<PointerScroll>,
    nodes: Query<&MiniImage>,
    mut owner: NonSendMut<HostOwner>,
    keys: Option<Res<ButtonInput<KeyCode>>>,
    guard: super::super::modal::ModalGuard,
) {
    if owner.modal_active() || !guard.allows(event.entity) || event.y == 0. {
        return;
    }
    let Ok(image) = nodes.get(event.entity) else {
        return;
    };
    if image.0 != owner.generation() {
        return;
    }
    let Some(play) = &mut owner.play else {
        return;
    };
    if play.view.gameplay_input_blocked(&play.link) {
        return;
    }
    use crate::play::MinimapNavigation as Nav;
    let floor = keys
        .as_ref()
        .is_some_and(|keys| keys.any_pressed([KeyCode::ControlLeft, KeyCode::ControlRight]));
    let action = match (floor, event.y > 0.) {
        (true, true) => Nav::FloorDown,
        (true, false) => Nav::FloorUp,
        (false, true) => Nav::ZoomIn,
        (false, false) => Nav::ZoomOut,
    };
    let _ = play.view.navigate_minimap(action);
    event.propagate(false);
}
pub(super) fn was_dragged(state: &mut DragState) -> bool {
    std::mem::take(&mut state.dragged)
}
