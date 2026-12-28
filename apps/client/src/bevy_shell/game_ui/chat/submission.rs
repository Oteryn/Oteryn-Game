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
impl Pending {
    pub(super) fn is_message(&self) -> bool {
        self.field == Field::Message
    }
}
pub(super) struct Awaiting {
    entity: Entity,
    generation: u64,
    send: crate::play::feature_0007_chat::input::ChatSubmission,
    submitted: String,
    /// The sent text was edited away while waiting, so the editor holds a new line.
    replaced: bool,
    drafts: u64,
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
            let Some(send) = commands::submit(
                &play.link,
                pending.generation,
                owner.generation(),
                pending.mode,
                &submitted,
                state.drafts,
            ) else {
                return false;
            };
            // The outgoing intent already carries the chosen voice. Reset only after
            // enqueue succeeded, never on a failed or still-queued editor submission.
            if pending.channel.is_none() {
                state.mode = widgets::after_local_send(pending.mode, &submitted);
            }
            state.awaiting = Some(Awaiting {
                entity: pending.entity,
                generation: pending.generation,
                send,
                submitted,
                replaced: false,
                drafts: state.drafts,
            });
            true
        }
        Field::Recipient => {
            let name = text.value().to_string();
            // The Private button names a player; only Enter confirms the selected row.
            if pending.focus_message && name.trim().is_empty() {
                return false;
            }
            play.link.chat_channel_dialog_name(&name);
            play.link
                .chat_channel_dialog_confirm_entry(state.chosen.as_ref())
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
    let sent = perform(&owner, &mut state, &pending, text);
    // Chat Auto: a parked send hands the keyboard back to the game once it has been made.
    if pending.field == Field::Message
        && !pending.focus_message
        && play.link.chat_panel().console.mode == oteryn_client_ui::chat::ComposerMode::Auto
        && focus.get() == Some(pending.entity)
    {
        focus.clear();
    }
    if sent && pending.focus_message {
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
    let Some(mut awaiting) = state.awaiting.take() else {
        return;
    };
    let Some(play) = &owner.play else {
        return;
    };
    let panel = play.link.chat_panel();
    if awaiting.generation != owner.generation() || awaiting.send.scope != panel.scope {
        return;
    }
    if let Ok((Field::Message, text)) = fields.get(awaiting.entity)
        && !text.value().to_string().starts_with(&awaiting.submitted)
    {
        awaiting.replaced = true;
    }
    let Some(accepted) = awaiting.send.completion.accepted() else {
        state.awaiting = Some(awaiting);
        return;
    };
    if !accepted {
        return;
    }
    if state.drafts == awaiting.drafts
        && let Ok((Field::Message, mut text)) = fields.get_mut(awaiting.entity)
    {
        if editing(&text) {
            state.awaiting = Some(awaiting);
            return;
        }
        // What was typed after the sent text is the next draft, to the same recipient.
        let typed = text.value().to_string();
        if !awaiting.replaced
            && let Some(rest) = typed.strip_prefix(awaiting.submitted.as_str())
        {
            set_text(&mut text, &format!("{}{rest}", awaiting.send.retained));
        }
    }
    state.history.sent(awaiting.submitted);
}
pub(super) fn install_history(app: &mut App) {
    app.add_systems(PostUpdate, finish_history.after(submission::finish));
}
