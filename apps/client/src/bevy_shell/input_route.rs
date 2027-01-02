//! Hands the raw window events of a frame to the player's gestures and to the game.
#[cfg(feature = "live-ui")]
use super::input::live_editor_key;
use super::{
    game_ui::{GameRegions, modal::ModalGuard, parts::list::List, viewport::WorldViewport},
    input::{ChatComposer, belongs_to_window, hits, route_other},
    owner::HostOwner,
    primary_button::TakesEnter,
};
use bevy::{prelude::*, winit::RawWinitWindowEvent};
use oteryn_input_actions::{
    NormalizedInputEvent, PointerCoordinate, PointerDelta, PointerMotion, PointerPosition,
};
use oteryn_input_platform::InputPlatformAdapter;
#[derive(bevy::ecs::system::SystemParam)]
pub(in crate::bevy_shell) struct WorldInputUi<'w, 's> {
    pub(in crate::bevy_shell) viewport: Res<'w, WorldViewport>,
    pub(in crate::bevy_shell) regions: Res<'w, GameRegions>,
    pub(in crate::bevy_shell) guard: ModalGuard<'w, 's>,
    pub(in crate::bevy_shell) hits: hits::WorldPointerHits<'w, 's>,
    pub(in crate::bevy_shell) takes_enter: Query<'w, 's, (), TakesEnter>,
    pub(in crate::bevy_shell) lists: Query<'w, 's, &'static List>,
    #[cfg(feature = "live-ui")]
    pub(in crate::bevy_shell) editor: Option<Res<'w, super::ui::toolbar::editor::Editor>>,
}

pub(in crate::bevy_shell) struct NativeInput {
    pub(in crate::bevy_shell) adapter: InputPlatformAdapter,
    pub(in crate::bevy_shell) generation: Option<u64>,
    pub(in crate::bevy_shell) physical_pointer: Option<PointerPosition>,
}

pub(in crate::bevy_shell) fn route(
    mut raw: MessageReader<RawWinitWindowEvent>,
    mut input: NonSendMut<NativeInput>,
    mut owner: NonSendMut<HostOwner>,
    mut focus: ResMut<bevy::input_focus::InputFocus>,
    editors: Query<Option<&ChatComposer>, With<bevy::text::EditableText>>,
    ui: WorldInputUi,
    mut capture: super::game_ui::ItemPointerCapture,
) {
    if input.generation != Some(owner.generation()) {
        // Discard old gestures, but retain focus gained in the admission frame.
        let reset = input
            .adapter
            .reset_after_window_events(raw.read().map(|event| &event.event));
        capture.before(
            &owner,
            *ui.viewport,
            None,
            &NormalizedInputEvent::DeviceLost,
            false,
        );
        if let Some(play) = &mut owner.play {
            play.view.cancel_touch_controls();
        }
        owner.route_input(&reset, true);
        input.generation = Some(owner.generation());
        input.physical_pointer = None;
        return;
    }
    let modal = ui.guard.locks_input();
    let mut editing = focus.get().is_some_and(|e| editors.contains(e));
    let composer = focus
        .get()
        .is_some_and(|entity| editors.get(entity).is_ok_and(|marker| marker.is_some()));
    if (modal || owner.input_locked() || !input.adapter.focused())
        && let Some(play) = &mut owner.play
    {
        play.view.cancel_touch_controls();
    }
    for event in raw.read() {
        if let winit::event::WindowEvent::Touch(touch) = &event.event {
            if !modal
                && !owner.input_locked()
                && input.adapter.focused()
                && let Some(play) = &mut owner.play
            {
                use winit::event::TouchPhase;
                let point = Vec2::new(touch.location.x as f32, touch.location.y as f32);
                let (width, height) = play.view.scene().view().viewport_px();
                let size = UVec2::new(width, height);
                if touch.phase == TouchPhase::Started
                    && (ui.viewport.scene_point(point, size).is_none()
                        || !ui.hits.allows_pointer_start(
                            bevy::picking::pointer::PointerId::Touch(touch.id),
                            ui.regions.world,
                            point,
                        ))
                {
                    continue;
                }
                let phase = match touch.phase {
                    TouchPhase::Started => crate::play::TouchPhase::Started,
                    TouchPhase::Moved => crate::play::TouchPhase::Moved,
                    TouchPhase::Ended => crate::play::TouchPhase::Ended,
                    TouchPhase::Cancelled => crate::play::TouchPhase::Cancelled,
                };
                let local = point - ui.viewport.origin.as_vec2() - ui.viewport.scene_offset(size);
                if play
                    .view
                    .touch_input(&play.link, touch.id, phase, local.as_dvec2().to_array())
                    .is_err()
                {
                    play.view.cancel_touch_controls();
                }
            }
            continue;
        }
        if matches!(event.event, winit::event::WindowEvent::Focused(false))
            && let Some(play) = &mut owner.play
        {
            play.view.cancel_touch_controls();
        }
        let moves = moves_on_keypad(&event.event);
        let events = match input.adapter.process_window_event(&event.event) {
            Ok(events) => events,
            Err(_) => input.adapter.notify_device_lost(),
        };
        for event in events.into_iter().map(super::input::side_buttons::as_key) {
            #[cfg(feature = "live-ui")]
            if ui.editor.is_some() && live_editor_key(&event) {
                continue;
            }
            if let NormalizedInputEvent::PointerMoved { position, .. } = &event {
                input.physical_pointer = Some(*position);
            }
            let physical = input
                .physical_pointer
                .map(|position| Vec2::new(position.x().get() as f32, position.y().get() as f32));
            // Pointer ownership decides whether a mouse gesture may leave an editor.
            // Active item drops keep this broad permission even outside the world.
            let allowed = input.adapter.focused() && !modal && !owner.input_locked();
            let consumed = capture.before(&owner, *ui.viewport, physical, &event, allowed);
            let world_owned =
                physical.is_some_and(|point| ui.hits.allows_world_start(ui.regions.world, point));
            let blocked = !input.adapter.focused() || modal || consumed;
            let keyboard_lost = !input.adapter.focused() || modal;
            match event {
                NormalizedInputEvent::PointerMoved { position, motion } => {
                    if consumed || !world_owned {
                        owner.lose_pointer(keyboard_lost);
                        continue;
                    }
                    if let Some(position) = map_pointer(&owner, *ui.viewport, position) {
                        owner.route_input(
                            &[NormalizedInputEvent::PointerMoved { position, motion }],
                            !input.adapter.focused() || !ui.guard.allows(ui.regions.world),
                        );
                    } else {
                        owner.lose_pointer(keyboard_lost);
                    }
                }
                event @ (NormalizedInputEvent::MouseButton { .. }
                | NormalizedInputEvent::Wheel { .. }) => {
                    // Resize, DPI, UI scale and world zoom may change without CursorMoved.
                    // Reproject the retained physical cursor before the button reaches picking.
                    let raw_position = input.physical_pointer;
                    if consumed || !world_owned {
                        owner.lose_pointer(keyboard_lost);
                    } else if let Some(position) = raw_position
                        .and_then(|position| map_pointer(&owner, *ui.viewport, position))
                        && let Ok(zero) = PointerDelta::new(0)
                    {
                        if matches!(
                            event,
                            NormalizedInputEvent::MouseButton {
                                state: oteryn_input_actions::ButtonState::Pressed,
                                ..
                            }
                        ) && !modal
                        {
                            focus.clear();
                            editing = false;
                        }
                        owner.route_input(
                            &[
                                NormalizedInputEvent::PointerMoved {
                                    position,
                                    motion: PointerMotion::new(zero, zero),
                                },
                                event.clone(),
                            ],
                            !input.adapter.focused() || !ui.guard.allows(ui.regions.world),
                        );
                    } else {
                        owner.lose_pointer(keyboard_lost);
                    }
                    capture.after_press(
                        &owner,
                        *ui.viewport,
                        physical,
                        &event,
                        allowed,
                        world_owned && !consumed,
                    );
                }
                event => {
                    if matches!(
                        event,
                        NormalizedInputEvent::DeviceLost
                            | NormalizedInputEvent::FocusChanged { focused: false }
                            | NormalizedInputEvent::CaptureChanged { captured: false }
                    ) {
                        input.physical_pointer = None;
                    }
                    let editor = (editing && !(composer && moves)).then_some(composer);
                    if belongs_to_window(&ui.guard, &event, editor) {
                        continue;
                    }
                    let focused = (&ui.takes_enter, &ui.lists);
                    route_other(&mut owner, &focus, focused, event, blocked, editor);
                }
            }
        }
    }
}

/// Whether the key is one of the keypad that writes no number, because Num Lock is off. It walks
/// like an arrow then, also while the chat field has the keyboard.
fn moves_on_keypad(event: &winit::event::WindowEvent) -> bool {
    let winit::event::WindowEvent::KeyboardInput { event, .. } = event else {
        return false;
    };
    event.location == winit::keyboard::KeyLocation::Numpad && is_a_move(&event.logical_key)
}

fn is_a_move(key: &winit::keyboard::Key) -> bool {
    use winit::keyboard::{Key, NamedKey};
    matches!(
        key,
        Key::Named(
            NamedKey::ArrowUp
                | NamedKey::ArrowDown
                | NamedKey::ArrowLeft
                | NamedKey::ArrowRight
                | NamedKey::Home
                | NamedKey::End
                | NamedKey::PageUp
                | NamedKey::PageDown
        )
    )
}

// Keep scene pixels for fixed controls; PlayView::click_tile reverses world scrolling.
pub(in crate::bevy_shell) fn map_pointer(
    owner: &HostOwner,
    viewport: WorldViewport,
    position: PointerPosition,
) -> Option<PointerPosition> {
    let (w, h) = owner.play.as_ref()?.view.scene().view().viewport_px();
    let point = viewport.scene_point(
        Vec2::new(position.x().get() as f32, position.y().get() as f32),
        UVec2::new(w, h),
    )?;
    Some(PointerPosition::new(
        PointerCoordinate::new(point.x as i32).ok()?,
        PointerCoordinate::new(point.y as i32).ok()?,
    ))
}

impl Default for NativeInput {
    fn default() -> Self {
        Self {
            adapter: InputPlatformAdapter::new(),
            generation: None,
            physical_pointer: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use winit::keyboard::{Key, NamedKey};

    #[test]
    fn a_keypad_key_without_a_number_walks_while_the_player_writes() {
        for key in [
            NamedKey::ArrowUp,
            NamedKey::ArrowLeft,
            NamedKey::Home,
            NamedKey::PageDown,
        ] {
            assert!(is_a_move(&Key::Named(key)), "{key:?}");
        }
        assert!(!is_a_move(&Key::Character("8".into())));
        assert!(!is_a_move(&Key::Named(NamedKey::Enter)));
    }
}
