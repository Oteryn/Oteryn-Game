//! Reuse the production winit normalizer; world pointers use the current physical viewport.
pub(super) mod hits;
pub(super) mod side_buttons;
use super::{
    game_ui::{GameRegions, modal::ModalGuard, viewport::WorldViewport},
    owner::HostOwner,
    primary_button::TakesEnter,
};
use bevy::{prelude::*, winit::RawWinitWindowEvent};
use oteryn_input_actions::{
    NormalizedInputEvent, PointerCoordinate, PointerDelta, PointerMotion, PointerPosition,
};
use oteryn_input_platform::InputPlatformAdapter;
#[derive(bevy::ecs::system::SystemParam)]
pub(super) struct WorldInputUi<'w, 's> {
    viewport: Res<'w, WorldViewport>,
    regions: Res<'w, GameRegions>,
    guard: ModalGuard<'w, 's>,
    hits: hits::WorldPointerHits<'w, 's>,
    takes_enter: Query<'w, 's, (), TakesEnter>,
    #[cfg(feature = "live-ui")]
    editor: Option<Res<'w, super::ui::toolbar::editor::Editor>>,
}
/// The chat's message field and its lines: arrows and hotkeys stay with the game while they have
/// the keyboard.
#[derive(Component)]
pub(in crate::bevy_shell) struct ChatComposer;

pub(super) struct NativeInput {
    adapter: InputPlatformAdapter,
    generation: Option<u64>,
    physical_pointer: Option<PointerPosition>,
}
pub(super) fn route(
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
        let events = match input.adapter.process_window_event(&event.event) {
            Ok(events) => events,
            Err(_) => input.adapter.notify_device_lost(),
        };
        for event in events.into_iter().map(side_buttons::as_key) {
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
                    let editor = editing.then_some(composer);
                    if belongs_to_window(&ui.guard, &event, editor) {
                        continue;
                    }
                    route_other(&mut owner, &focus, &ui.takes_enter, event, blocked, editor);
                }
            }
        }
    }
}
/// Escape closes the front window, Enter confirms it unless the chat sends its text, and the
/// arrows step through its list: none of them may act in the game as well. A window that waits for
/// a key takes them all, as `editKeybindKeyDown` of OTClient grabs the keyboard.
pub(super) fn belongs_to_window(
    guard: &ModalGuard,
    event: &NormalizedInputEvent,
    editor: Option<bool>,
) -> bool {
    use oteryn_input_actions::{ButtonState, Modifiers};
    let NormalizedInputEvent::Key {
        code,
        state: ButtonState::Pressed,
        modifiers,
        ..
    } = event
    else {
        return false;
    };
    if editor.is_none() && guard.captures_keys() {
        return true;
    }
    match code.get() {
        41 => guard.window_open(),
        40 | 88 => editor != Some(true) && guard.window_open(),
        81 | 82 => *modifiers == Modifiers::NONE && guard.steps_list(),
        _ => false,
    }
}
/// Routes every event that is not the pointer's.
pub(super) fn route_other(
    owner: &mut HostOwner,
    focus: &bevy::input_focus::InputFocus,
    takes_enter: &Query<(), TakesEnter>,
    event: NormalizedInputEvent,
    blocked: bool,
    editor: Option<bool>,
) {
    // Enter activates the focused control; it must not open the chat as well.
    if focus
        .get()
        .is_some_and(|entity| takes_enter.contains(entity))
        && oteryn_client_ui::chat::enter_key(std::slice::from_ref(&event))
    {
        return;
    }
    route_keyboard(owner, event, blocked, editor);
}
/// F10 alone opens and closes the live UI editor, so it must not mute the sound as well.
#[cfg(any(test, feature = "live-ui"))]
fn live_editor_key(event: &NormalizedInputEvent) -> bool {
    use oteryn_input_actions::{ButtonState, Modifiers};
    matches!(event, NormalizedInputEvent::Key { code, state: ButtonState::Pressed, modifiers, .. }
        if code.get() == 67 && *modifiers == Modifiers::NONE)
}
pub(super) fn route_keyboard(
    owner: &mut HostOwner,
    event: NormalizedInputEvent,
    blocked: bool,
    editor: Option<bool>,
) {
    use oteryn_input_actions::Modifier;
    if !blocked
        && editor != Some(false)
        && owner.play.is_some()
        && !owner.input_locked()
        && matches!(&event, NormalizedInputEvent::Key { code, modifiers, state: oteryn_input_actions::ButtonState::Pressed, repeat: false }
            if code.get() == 55 && *modifiers == oteryn_input_actions::Modifiers::one(Modifier::Control))
    {
        owner.view_mode.cycle();
        return;
    }
    // Typing a letter in the chat must not end a held walk, so its key is dropped, not a reset.
    if !blocked && editor == Some(true) && chat_takes(owner, &event) {
        return;
    }
    owner.route_input(&[event], blocked || editor == Some(false));
}
/// Whether the chat field keeps this key press from the game. The field of the reference client
/// (`console.otui`, `shift-navigation`; `uitextedit.cpp`) takes no arrow without Shift and no
/// Escape: the character walks, turns and stops while the player writes.
fn chat_takes(owner: &HostOwner, event: &NormalizedInputEvent) -> bool {
    use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers};
    let NormalizedInputEvent::Key {
        code,
        modifiers,
        state: ButtonState::Pressed,
        ..
    } = event
    else {
        return false;
    };
    let plain = *modifiers == Modifiers::NONE;
    let control = *modifiers == Modifiers::one(Modifier::Control);
    if *code == KeyCode::ESCAPE {
        // Escape closes an open channel dialog and stops nothing.
        return !plain
            || owner
                .play
                .as_ref()
                .is_some_and(|play| play.link.chat_panel().console.dialog.open);
    }
    match code.get() {
        // Shift with Up and Down is the chat's own history; Alt is free for turning.
        79..=82 => {
            let turning = *modifiers == Modifiers::one(Modifier::Alt)
                && owner.settings.preferences.rotation_modifier == "ALT";
            !(plain || control || turning)
        }
        // Ctrl+A clears the field, Ctrl+C, X and V use the clipboard.
        4 | 6 | 25 | 27 if control => true,
        58..=69 | 104..=115 => false,
        _ => {
            !(modifiers.contains(Modifier::Control)
                || modifiers.contains(Modifier::Alt)
                || modifiers.contains(Modifier::Super))
        }
    }
}
// Keep scene pixels for fixed controls; PlayView::click_tile reverses world scrolling.
fn map_pointer(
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

/// Ctrl+Alt+Z opens the explored-world overview. Exact modifiers: F10 belongs to
/// audio mute and Ctrl+Alt+Shift+F10 to notification banners.
pub(super) fn satellite_key(events: &[NormalizedInputEvent]) -> bool {
    use oteryn_input_actions::{ButtonState, Modifier, Modifiers};
    let chord = Modifiers::one(Modifier::Control).with(Modifier::Alt);
    events.iter().any(|event| {
        matches!(event, NormalizedInputEvent::Key { code, state: ButtonState::Pressed, modifiers, repeat: false }
            if code.get() == 29 && *modifiers == chord)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stationary_cursor_is_remapped_after_viewport_changes()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut owner = HostOwner::new(None)?;
        let view = crate::play::PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?;
        let (w, h) = view.scene().view().viewport_px();
        let (link, _commands, _events) = crate::play::play_channel();
        owner.play = Some(super::super::owner::ActivePlay { view, link });
        let mut viewport = WorldViewport {
            origin: UVec2::new(4, 28),
            size: UVec2::new(w + 80, h + 32),
        };
        let position =
            PointerPosition::new(PointerCoordinate::new(64)?, PointerCoordinate::new(64)?);
        let first = map_pointer(&owner, viewport, position).ok_or("first cursor projection")?;
        assert_eq!((first.x().get(), first.y().get()), (20, 20));
        viewport.origin.x += 10;
        let shifted = map_pointer(&owner, viewport, position).ok_or("stationary cursor remap")?;
        assert_eq!((shifted.x().get(), shifted.y().get()), (10, 20));
        viewport.origin.x += 100;
        assert!(map_pointer(&owner, viewport, position).is_none());
        Ok(())
    }
    #[test]
    fn the_live_editor_takes_only_the_plain_f10_press() -> Result<(), Box<dyn std::error::Error>> {
        use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers};
        let banners = Modifiers::one(Modifier::Control)
            .with(Modifier::Alt)
            .with(Modifier::Shift);
        for (code, state, modifiers, taken) in [
            (67, ButtonState::Pressed, Modifiers::NONE, true),
            (67, ButtonState::Pressed, banners, false),
            (67, ButtonState::Released, Modifiers::NONE, false),
            (68, ButtonState::Pressed, Modifiers::NONE, false),
        ] {
            let event = NormalizedInputEvent::Key {
                code: KeyCode::new(code)?,
                state,
                modifiers,
                repeat: false,
            };
            assert_eq!(live_editor_key(&event), taken, "{event:?}");
        }
        Ok(())
    }
    #[test]
    fn focused_composer_preserves_help_channel_shortcut() -> Result<(), Box<dyn std::error::Error>>
    {
        use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers};
        let mut owner = HostOwner::new(None)?;
        let (link, mut commands, outbox) = crate::play::play_channel();
        crate::play::feature_0007_chat::protocol::bevy_chat_fixture(
            &outbox,
            Default::default(),
            vec![],
        );
        owner.play = Some(super::super::owner::ActivePlay {
            view: crate::play::PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?,
            link,
        });
        owner.phase = super::super::owner::Phase::Playing;
        route_keyboard(
            &mut owner,
            NormalizedInputEvent::Key {
                code: KeyCode::new(11)?,
                state: ButtonState::Pressed,
                modifiers: Modifiers::one(Modifier::Control),
                repeat: false,
            },
            false,
            Some(true),
        );
        assert!(
            std::iter::from_fn(|| commands.try_recv().ok()).any(|command| matches!(
                command,
                crate::combat_input::PlayCommand::ChatPublic(oteryn_session::ChatIntent::OpenRoom(
                    oteryn_session::ChatRoom::Help
                ))
            ))
        );
        Ok(())
    }
}
