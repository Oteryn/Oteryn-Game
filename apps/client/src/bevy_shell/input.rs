//! Reuse the production winit normalizer; world pointers use the current physical viewport.
pub(super) mod hits;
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
/// The systems that hand the input of a frame to the game; others order themselves against it.
#[derive(SystemSet, Clone, Debug, PartialEq, Eq, Hash)]
pub(in crate::bevy_shell) struct RouteInput;

/// The chat's message field and its lines: arrows and hotkeys stay with the game while they have
/// the keyboard.
#[derive(Component)]
pub(in crate::bevy_shell) struct ChatComposer;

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
pub(super) fn live_editor_key(event: &NormalizedInputEvent) -> bool {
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
