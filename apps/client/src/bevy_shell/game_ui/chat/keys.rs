//! Who has the keyboard while the chat is on: the message field, except for the keys that its
//! OTClient counterpart leaves to the game (`console.otui`, `shift-navigation`).
use super::*;
use bevy::{
    input::{ButtonState, keyboard::KeyboardInput},
    text::{EditableTextSystems, TextEdit},
};
use oteryn_client_ui::chat::ComposerMode;

pub(super) fn install(app: &mut App) {
    app.add_systems(PostUpdate, field_arrows.before(EditableTextSystems));
}

/// The arrows walk, so they leave the caret alone; Shift with Left or Right moves it.
pub(super) fn field_arrows(mut fields: Query<(&Field, &mut EditableText)>) {
    for (field, mut text) in &mut fields {
        if *field != Field::Message || !text.pending_edits.iter().any(arrow) {
            continue;
        }
        text.pending_edits.retain_mut(|edit| {
            match edit {
                TextEdit::Left(selects @ true) | TextEdit::Right(selects @ true) => {
                    *selects = false;
                }
                edit => return !arrow(edit),
            }
            true
        });
    }
}

fn arrow(edit: &TextEdit) -> bool {
    matches!(
        edit,
        TextEdit::Left(_)
            | TextEdit::Right(_)
            | TextEdit::WordLeft(_)
            | TextEdit::WordRight(_)
            | TextEdit::Up(_)
            | TextEdit::Down(_)
    )
}

/// With the chat on, the keyboard belongs to the message field unless a window or another
/// text field has it: a click on the map or on a button does not take it away.
#[allow(clippy::too_many_arguments)]
pub(super) fn hold_focus(
    owner: NonSend<HostOwner>,
    state: Res<ChatState>,
    guard: ModalGuard,
    buttons: Option<Res<ButtonInput<MouseButton>>>,
    mods: Option<Res<ButtonInput<KeyCode>>>,
    mut keys: MessageReader<KeyboardInput>,
    mut focus: ResMut<InputFocus>,
    alive: Query<()>,
    editors: Query<&EditableText, Without<Field>>,
    mut fields: Query<(Entity, &Field, &mut EditableText), Without<bevy::ui::InteractionDisabled>>,
) {
    let on = owner.play.as_ref().is_some_and(|play| {
        play.link.preference_chat_open()
            && matches!(
                play.link.chat_panel().console.mode,
                ComposerMode::On | ComposerMode::Temporary
            )
    });
    if !on
        || state.generation != Some(owner.generation())
        || owner.input_locked()
        || guard.locks_input()
    {
        keys.clear();
        return;
    }
    let released = buttons.is_some_and(|buttons| buttons.just_released(MouseButton::Left));
    // An open window keeps its own Enter and arrows; a click on the map beside it, which leaves
    // nothing focused, gives the keyboard back to the message field.
    if (owner.modal_active() || guard.window_open()) && !(released && focus.get().is_none()) {
        keys.clear();
        return;
    }
    // A key typed over a marked chat line is the first letter of the next message.
    let command = mods.is_some_and(|mods| {
        mods.any_pressed([
            KeyCode::ControlLeft,
            KeyCode::ControlRight,
            KeyCode::AltLeft,
            KeyCode::AltRight,
            KeyCode::SuperLeft,
            KeyCode::SuperRight,
        ])
    });
    let mut typed = String::new();
    for key in keys.read() {
        if key.state == ButtonState::Pressed
            && !command
            && let Some(text) = &key.text
        {
            typed.extend(text.chars().filter(|letter| !letter.is_control()));
        }
    }
    let take = match focus.get() {
        None => {
            typed.clear();
            true
        }
        Some(entity) if state.row_entities.contains(&entity) => {
            let marked = editors.get(entity).is_ok_and(|row| {
                row.editor()
                    .selected_text()
                    .is_some_and(|text| !text.is_empty())
            });
            !typed.is_empty() || released && !marked
        }
        Some(entity) => {
            typed.clear();
            !alive.contains(entity)
                || released && !editors.contains(entity) && !fields.contains(entity)
        }
    };
    if !take {
        return;
    }
    for (entity, field, mut text) in &mut fields {
        if *field == Field::Message {
            focus.set(entity, FocusCause::Navigated);
            if !typed.is_empty() {
                text.queue_edit(TextEdit::TextEnd(false));
                text.queue_edit(TextEdit::Insert(typed.into()));
            }
            break;
        }
    }
}
