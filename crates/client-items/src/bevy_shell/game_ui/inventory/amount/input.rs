use super::*;
use crate::bevy_shell::game_ui::modal::ModalGuard;
use bevy::{
    clipboard::Clipboard,
    input::keyboard::KeyboardInput,
    input_focus::{FocusedInput, InputFocus},
    text::{FontCx, LayoutCx, TextEdit},
    ui_widgets::ValueChange,
};

/// What the text field needs to take its queued edits before its own turn in the frame.
pub(super) type Typing<'w> = (
    Option<ResMut<'w, FontCx>>,
    Option<ResMut<'w, LayoutCx>>,
    Option<ResMut<'w, Clipboard>>,
);

/// Stands where Enter was pressed among the typed keys; the field itself does nothing with it.
const ENTER: TextEdit = TextEdit::ScrollByLines(0.);

/// Page Up, Page Down and Enter edit nothing in the field, so they leave a mark of their own.
pub(super) fn mark(event: On<FocusedInput<KeyboardInput>>, mut fields: Query<&mut EditableText>) {
    let input = &event.input;
    if input.state != bevy::input::ButtonState::Pressed {
        return;
    }
    let mark = match input.key_code {
        KeyCode::PageUp => TextEdit::Up(false),
        KeyCode::PageDown => TextEdit::Down(false),
        KeyCode::Enter | KeyCode::NumpadEnter if !input.repeat => ENTER,
        _ => return,
    };
    if let Ok(mut editor) = fields.get_mut(event.focused_entity) {
        editor.queue_edit(mark);
    }
}

/// Takes what was typed before the step key and returns what was typed after it. `None` while a
/// paste typed before the key is not there yet.
fn typed_before(
    editor: &mut EditableText,
    key: KeyCode,
    (fonts, layout, clipboard): &mut Typing,
) -> Option<Vec<TextEdit>> {
    // The arrow keys also move the caret, which marks their place among the typed keys.
    let place = editor.pending_edits.iter().position(|edit| {
        matches!(
            (key, edit),
            (KeyCode::ArrowUp | KeyCode::PageUp, TextEdit::Up(_))
                | (KeyCode::ArrowDown | KeyCode::PageDown, TextEdit::Down(_))
                | (
                    KeyCode::ArrowLeft,
                    TextEdit::Left(_) | TextEdit::WordLeft(_)
                )
                | (
                    KeyCode::ArrowRight,
                    TextEdit::Right(_) | TextEdit::WordRight(_)
                )
        )
    });
    let mut later = place.map_or_else(Vec::new, |place| editor.pending_edits.split_off(place));
    if let (Some(fonts), Some(layout), Some(clipboard)) = (fonts, layout, clipboard) {
        editor.apply_pending_edits(fonts, &mut layout.0, clipboard, |_| true);
    }
    if editor.pending_paste.is_some() {
        editor.pending_edits.append(&mut later);
        return None;
    }
    Some(later.into_iter().skip(1).collect())
}
pub(super) fn changed(
    event: On<ValueChange<String>>,
    guard: ModalGuard,
    mut fields: Query<(&Field, &mut EditableText)>,
    owner: NonSend<HostOwner>,
    mut ui: ResMut<InventoryUi>,
) {
    if !guard.allows(event.source) {
        return;
    }
    let Ok((field, mut editor)) = fields.get_mut(event.source) else {
        return;
    };
    if !super::super::actions::prompt_current(field.0, &owner, &ui) {
        return;
    }
    set_draft(&owner, &mut ui, field.0, event.value.clone());
    set_editor(&mut editor, &event.value);
}
/// Bridge upstream completed edits into the same ValueChange observer used by native widget callers.
pub(super) fn edited(
    mut commands: Commands,
    fields: Query<(Entity, &Field, &EditableText), Changed<EditableText>>,
    guard: ModalGuard,
    ui: Res<InventoryUi>,
) {
    for (entity, field, editor) in &fields {
        let raw = editor.value().to_string();
        if ui.prompt == Some(field.0) && raw != value(&ui) && guard.allows(entity) {
            commands.trigger(ValueChange {
                source: entity,
                value: raw,
                is_final: false,
            });
        }
    }
}
pub(in crate::bevy_shell::game_ui::inventory) fn prepare_confirm(
    prompt: Prompt,
    fields: &Query<(&Field, &EditableText)>,
    owner: &HostOwner,
    ui: &mut InventoryUi,
) -> bool {
    let Some((_, editor)) = fields.iter().find(|(field, _)| field.0 == prompt) else {
        return false;
    };
    if editor
        .pending_edits
        .iter()
        .any(bevy::text::TextEdit::is_destructive)
        || editor.pending_paste.is_some()
    {
        ui.pending_amount_confirm = Some(prompt);
        return true;
    }
    set_draft(owner, ui, prompt, editor.value().to_string());
    false
}
pub(super) fn keyboard(
    mut keys: MessageReader<KeyboardInput>,
    guard: ModalGuard,
    (focus, buttons): (Res<InputFocus>, Query<(), With<Control>>),
    mut fields: Query<(Entity, &Field, &mut EditableText)>,
    owner: NonSend<HostOwner>,
    mut ui: ResMut<InventoryUi>,
    mut typing: Typing,
) {
    // The keys belong to the window, whatever had the keyboard when it opened; a focused button
    // of the window keeps its own keys but Escape.
    let on_button = focus.get().is_some_and(|entity| buttons.contains(entity));
    let field = fields
        .iter_mut()
        .find(|(entity, ..)| guard.allows(*entity))
        .map(|(_, field, editor)| (field, editor));
    let Some((field, mut editor)) = field else {
        keys.clear();
        return;
    };
    if !super::super::actions::prompt_current(field.0, &owner, &ui)
        || owner
            .play
            .as_ref()
            .is_some_and(|play| play.link.server_modal_active())
    {
        keys.clear();
        return;
    }
    let mut unread = false;
    for key in keys.read() {
        if key.state != bevy::input::ButtonState::Pressed
            || on_button && key.key_code != KeyCode::Escape
        {
            continue;
        }
        // Enter took the amount as it was then; only Escape still acts.
        if ui.pending_amount_confirm == Some(field.0) && key.key_code != KeyCode::Escape {
            continue;
        }
        // `handleItemInteraction` in OTClient's `gameinterface.lua`; a held key repeats.
        let step = match key.key_code {
            KeyCode::ArrowUp | KeyCode::ArrowRight => 1,
            KeyCode::ArrowDown | KeyCode::ArrowLeft => -1,
            KeyCode::PageUp => 10,
            KeyCode::PageDown => -10,
            _ => 0,
        };
        if step != 0 {
            let Some(later) = typed_before(&mut editor, key.key_code, &mut typing) else {
                unread = true;
                continue;
            };
            let typed = editor.value().to_string();
            if typed != value(&ui) {
                set_draft(&owner, &mut ui, field.0, typed);
            }
            change_count(&owner, &mut ui, field.0, Some(step));
            // `edited` must not bring the old amount back.
            let raw = value(&ui);
            set_editor(&mut editor, &raw);
            editor.pending_edits.extend(later);
            continue;
        }
        if key.repeat {
            continue;
        }
        match key.key_code {
            // The amount misses a step that came before the pasted text.
            KeyCode::Enter | KeyCode::NumpadEnter if unread => {}
            KeyCode::Enter | KeyCode::NumpadEnter => {
                let edits = &mut editor.pending_edits;
                if let Some(place) = edits.iter().position(|edit| *edit == ENTER) {
                    edits.truncate(place);
                }
                ui.pending_amount_confirm = Some(field.0);
            }
            KeyCode::Escape => {
                ui.pending_amount_confirm = None;
                super::super::actions::choose(
                    Control::Cancel {
                        generation: field.0.generation,
                        prompt: Some(field.0),
                    },
                    &owner,
                    &mut ui,
                );
            }
            _ => {}
        }
    }
}
pub(super) fn finish_confirm(
    guard: ModalGuard,
    fields: Query<(Entity, &Field, &EditableText)>,
    owner: NonSend<HostOwner>,
    mut ui: ResMut<InventoryUi>,
) {
    let Some(prompt) = ui.pending_amount_confirm else {
        return;
    };
    let Some((entity, _, editor)) = fields.iter().find(|(_, field, _)| field.0 == prompt) else {
        ui.pending_amount_confirm = None;
        return;
    };
    if !guard.allows(entity)
        || owner
            .play
            .as_ref()
            .is_some_and(|play| play.link.server_modal_active())
    {
        ui.pending_amount_confirm = None;
        return;
    }
    // Clipboard reads may remain pending across frames; never submit the old displayed value.
    if editor.pending_paste.is_some()
        || editor
            .pending_edits
            .iter()
            .any(bevy::text::TextEdit::is_destructive)
    {
        return;
    }
    ui.pending_amount_confirm = None;
    set_draft(&owner, &mut ui, prompt, editor.value().to_string());
    confirm(&owner, &mut ui, prompt);
}
