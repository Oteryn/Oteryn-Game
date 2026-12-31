//! Chat input placeholder text, tab cycling and focus release.
use super::*;

/// Tab and Shift+Tab in the chat input switch channels, as in the game view, instead of
/// moving the focus, while the player keeps these keys for it.
pub fn tab_cycle(
    mut event: On<bevy::input_focus::FocusedInput<bevy::input::keyboard::KeyboardInput>>,
    owner: NonSend<HostOwner>,
    keys: Option<Res<ButtonInput<KeyCode>>>,
) {
    let key = &event.input;
    if key.key_code != KeyCode::Tab || key.state != bevy::input::ButtonState::Pressed || key.repeat
    {
        return;
    }
    event.propagate(false);
    if owner.modal_active() {
        return;
    }
    let held = |pair: [KeyCode; 2]| keys.as_ref().is_some_and(|keys| keys.any_pressed(pair));
    // The game routes Tab with these keys itself.
    if held([KeyCode::ControlLeft, KeyCode::ControlRight])
        || held([KeyCode::AltLeft, KeyCode::AltRight])
        || held([KeyCode::SuperLeft, KeyCode::SuperRight])
    {
        return;
    }
    let chord = if held([KeyCode::ShiftLeft, KeyCode::ShiftRight]) {
        "SHIFT+TAB"
    } else {
        "TAB"
    };
    let Some(play) = &owner.play else {
        return;
    };
    use crate::play::UtilityAction;
    match owner.settings.preferences.utility_of_key(chord, true) {
        Some(UtilityAction::NextChannel) => play.link.chat_channel_cycle(true),
        Some(UtilityAction::PreviousChannel) => play.link.chat_channel_cycle(false),
        _ => {}
    }
}

/// The caption of a tab with a line the player has not read, one second after that line.
const UNREAD_TAB: Color = Color::srgb_u8(247, 95, 95);
/// The same caption in the first second (OTClient's `changeNewNessageColor`).
const NEW_LINE_TAB: Color = Color::srgb_u8(223, 223, 223);

/// The selected tab's caption is white and the others grey; an unread one turns light and,
/// after a second, red.
pub fn tab_colors(
    controls: Query<(&Control, Has<bevy::ui::Checked>, Has<UnreadTab>, &Children)>,
    mut captions: Query<&mut TextColor, With<source::ButtonCaption>>,
    time: Option<Res<Time<Real>>>,
    mut since: Local<Vec<(commands::Tab, std::time::Duration)>>,
) {
    let now = time.map(|time| time.elapsed()).unwrap_or_default();
    since.retain(|(tab, _)| {
        controls.iter().any(|(control, checked, unread, _)| {
            unread && !checked && matches!(&control.action, Action::Tab(open) if open == tab)
        })
    });
    for (control, checked, unread, children) in &controls {
        let Action::Tab(tab) = &control.action else {
            continue;
        };
        let color = if unread && !checked {
            let start = if let Some((_, start)) = since.iter().find(|(open, _)| open == tab) {
                *start
            } else {
                since.push((tab.clone(), now));
                now
            };
            if now.saturating_sub(start) >= std::time::Duration::from_secs(1) {
                UNREAD_TAB
            } else {
                NEW_LINE_TAB
            }
        } else if let Some(table) = &crate::bevy_shell::game_ui::otui::TAB_CAPTIONS {
            source::caption_state(table, false, false, checked, false, unread).0
        } else if checked {
            ACTIVE_TAB
        } else {
            INACTIVE_TAB
        };
        for child in children {
            if let Ok(mut caption) = captions.get_mut(*child)
                && caption.0 != color
            {
                caption.0 = color;
            }
        }
    }
}

/// Shows the input hint while the message field is empty, also while it has the keyboard.
pub fn placeholder(
    owner: NonSend<HostOwner>,
    fields: Query<(&Field, &EditableText)>,
    mut hints: Query<(&mut Visibility, &mut Text), With<Placeholder>>,
) {
    use oteryn_client_ui::chat::ComposerMode;
    let mode = owner
        .play
        .as_ref()
        .map_or(ComposerMode::On, |play| play.link.chat_panel().console.mode);
    let polish =
        oteryn_client_ui::localization::current() == oteryn_client_ui::localization::Language::Pl;
    let hint = match (mode == ComposerMode::Auto, polish) {
        (true, true) => "Kliknij, aby pisać",
        (false, true) => "Wpisz wiadomość",
        (true, false) => AUTO_PLACEHOLDER,
        (false, false) => PLACEHOLDER,
    };
    let shown = mode != ComposerMode::Off
        && fields
            .iter()
            .any(|(field, text)| *field == Field::Message && text.value() == "");
    let wanted = if shown {
        Visibility::Inherited
    } else {
        Visibility::Hidden
    };
    for (mut visibility, mut text) in &mut hints {
        if *visibility != wanted {
            *visibility = wanted;
        }
        if text.0 != hint {
            hint.clone_into(&mut text.0);
        }
    }
}

/// Shows for a few seconds why the last line was not sent.
pub(in crate::bevy_shell::game_ui::chat) fn composer_feedback(
    owner: NonSend<HostOwner>,
    time: Option<Res<Time<Real>>>,
    mut shown: Local<(String, std::time::Duration, u64)>,
    mut widgets: Query<(&mut Text, &mut Node), With<ComposerFeedback>>,
) {
    let now = time.map(|time| time.elapsed()).unwrap_or_default();
    let panel = owner.play.as_ref().map(|play| play.link.chat_panel());
    let refusals = panel.as_ref().map_or(0, |panel| panel.console.refusals);
    let value = panel
        .filter(|panel| panel.console.presentation.feedback && panel.console.filters.information)
        .and_then(|panel| panel.feedback)
        .unwrap_or_default();
    // The same refusal of a second line is shown again.
    if shown.0 != value || shown.2 != refusals {
        // As long as OTClient shows a status message of this length.
        let visible = (value.chars().count() as u64 * 50).max(4000);
        *shown = (
            value,
            now + std::time::Duration::from_millis(visible),
            refusals,
        );
    }
    let display = if shown.0.is_empty() || now >= shown.1 {
        Display::None
    } else {
        Display::Flex
    };
    for (mut text, mut node) in &mut widgets {
        if text.0 != shown.0 {
            text.0.clone_from(&shown.0);
        }
        if node.display != display {
            node.display = display;
        }
    }
}

/// Chat Auto: a mouse press outside the input (on the map or any other UI) ends typing.
pub fn auto_release(
    owner: NonSend<HostOwner>,
    buttons: Option<Res<ButtonInput<MouseButton>>>,
    mut focus: ResMut<InputFocus>,
    fields: Query<&Field>,
    areas: Query<&bevy::picking::hover::Hovered, With<InputArea>>,
) {
    let Some(play) = &owner.play else {
        return;
    };
    if play.link.chat_panel().console.mode != oteryn_client_ui::chat::ComposerMode::Auto
        || !buttons.is_some_and(|buttons| buttons.get_just_pressed().next().is_some())
        || areas.iter().any(|hovered| hovered.get())
    {
        return;
    }
    if focus
        .get()
        .is_some_and(|entity| fields.get(entity) == Ok(&Field::Message))
    {
        focus.clear();
    }
}
