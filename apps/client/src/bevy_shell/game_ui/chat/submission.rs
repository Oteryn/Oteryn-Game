//! A submitted editor waits for Bevy's queued edits without changing its destination.
use super::*;
use oteryn_client_ui::chat::{ChannelDialog, ChannelTab};

#[derive(Clone)]
pub(super) struct Pending {
    entity: Entity,
    generation: u64,
    field: Field,
    mode: Mode,
    tab: ConsoleTab,
    channel: Option<ChannelTab>,
    dialog: ChannelDialog,
    focus_message: bool,
}
pub(super) struct Awaiting {
    entity: Entity,
    generation: u64,
    scope: u64,
    submitted: String,
    retained: String,
}

fn editing(text: &EditableText) -> bool {
    text.pending_paste.is_some()
        || text
            .pending_edits
            .iter()
            .any(bevy::text::TextEdit::is_destructive)
}
pub(super) fn request(
    owner: &HostOwner,
    state: &mut ChatState,
    entity: Entity,
    field: Field,
    text: &mut EditableText,
    focus_message: bool,
) -> bool {
    let Some(play) = &owner.play else {
        return false;
    };
    if state.pending.is_some() || (field == Field::Message && state.awaiting.is_some()) {
        return false;
    }
    let panel = play.link.chat_panel();
    let pending = Pending {
        entity,
        generation: owner.generation(),
        field,
        mode: state.mode,
        tab: panel.console.tab,
        channel: panel.console.current,
        dialog: panel.console.dialog,
        focus_message,
    };
    if editing(text) {
        state.pending = Some(pending);
        false
    } else {
        perform(owner, state, &pending, text)
    }
}
fn perform(
    owner: &HostOwner,
    state: &mut ChatState,
    pending: &Pending,
    text: &EditableText,
) -> bool {
    let Some(play) = &owner.play else {
        return false;
    };
    match pending.field {
        Field::Message => {
            let submitted = text.value().to_string();
            if !commands::submit(
                &play.link,
                pending.generation,
                owner.generation(),
                pending.mode,
                &submitted,
            ) {
                return false;
            }
            let panel = play.link.chat_panel();
            let retained = if panel.text.starts_with('*') && panel.text != submitted {
                panel.text
            } else {
                String::new()
            };
            state.awaiting = Some(Awaiting {
                entity: pending.entity,
                generation: pending.generation,
                scope: panel.scope,
                submitted,
                retained,
            });
            true
        }
        Field::Recipient => {
            play.link
                .chat_channel_dialog_name(&text.value().to_string());
            play.link.chat_channel_dialog_confirm()
        }
    }
}
pub(super) fn finish(
    owner: NonSend<HostOwner>,
    mut state: ResMut<ChatState>,
    mut fields: Query<(Entity, &Field, &mut EditableText)>,
    mut focus: ResMut<InputFocus>,
    guard: ModalGuard,
) {
    let Some(pending) = state.pending.take() else {
        return;
    };
    let Some(play) = &owner.play else {
        return;
    };
    let panel = play.link.chat_panel();
    if pending.generation != owner.generation()
        || state.generation != Some(pending.generation)
        || owner.modal_active()
        || !guard.allows(pending.entity)
        || state.mode != pending.mode
        || panel.console.tab != pending.tab
        || panel.console.current != pending.channel
        || (pending.field == Field::Recipient && panel.console.dialog != pending.dialog)
    {
        return;
    }
    let Ok((_, field, text)) = fields.get(pending.entity) else {
        return;
    };
    if *field != pending.field {
        return;
    }
    if editing(text) {
        state.pending = Some(pending);
        return;
    }
    if perform(&owner, &mut state, &pending, text) && pending.focus_message {
        for (entity, field, _) in &mut fields {
            if *field == Field::Message {
                focus.set(entity, FocusCause::Navigated);
                break;
            }
        }
    }
}

pub(super) fn finish_history(
    owner: NonSend<HostOwner>,
    mut state: ResMut<ChatState>,
    mut fields: Query<(&Field, &mut EditableText)>,
) {
    let Some(awaiting) = state.awaiting.take() else {
        return;
    };
    let Some(play) = &owner.play else {
        return;
    };
    let panel = play.link.chat_panel();
    if awaiting.generation != owner.generation() || awaiting.scope != panel.scope {
        return;
    }
    if panel.pending {
        state.awaiting = Some(awaiting);
        return;
    }
    if panel.feedback.is_some() {
        return;
    }
    if let Ok((Field::Message, mut text)) = fields.get_mut(awaiting.entity)
        && !editing(&text)
        && text.value() == awaiting.submitted.as_str()
    {
        set_text(&mut text, &awaiting.retained);
    }
    state.history.sent(awaiting.submitted);
}
pub(super) fn install_history(app: &mut App) {
    app.add_systems(PostUpdate, finish_history.after(submission::finish));
}
