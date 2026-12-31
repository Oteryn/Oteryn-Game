//! A submitted editor waits for Bevy's queued edits without changing its destination.
use super::*;
use oteryn_client_ui::chat::{ChannelDialog, ChannelTab};

#[derive(Clone)]
pub struct Pending {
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
pub struct Awaiting {
    entity: Entity,
    /// Where the line went: a refused one never returns to the field of another tab.
    tab: ConsoleTab,
    channel: Option<ChannelTab>,
    generation: u64,
    send: crate::play::feature_0007_chat::input::ChatSubmission,
    submitted: String,
    drafts: u64,
}

fn editing(text: &EditableText) -> bool {
    text.pending_paste.is_some()
        || text
            .pending_edits
            .iter()
            .any(bevy::text::TextEdit::is_destructive)
}
pub fn request(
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
    if state.pending.is_some() {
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
    text: &mut EditableText,
) -> bool {
    let Some(play) = &owner.play else {
        return false;
    };
    match pending.field {
        Field::Message => {
            let submitted = text.value().to_string();
            // A line of blanks is not sent; OTClient clears it.
            if submitted.trim().is_empty() {
                set_text(text, "");
                return false;
            }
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
            // `sendCurrentMessage` of OTClient's console clears the field and remembers the line
            // at once, so the next line does not wait for the server.
            set_text(text, &send.retained);
            state.history.sent(submitted.clone());
            state.awaiting.push(Awaiting {
                entity: pending.entity,
                tab: pending.tab,
                channel: pending.channel.clone(),
                generation: pending.generation,
                send,
                submitted,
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
pub fn finish(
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
    let Ok((_, field, mut text)) = fields.get_mut(pending.entity) else {
        return;
    };
    if *field != pending.field {
        return;
    }
    if editing(&text) {
        state.pending = Some(pending);
        return;
    }
    let sent = perform(&owner, &mut state, &pending, &mut text);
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

/// A line that the server refused, or that never reached it, returns to an empty field.
pub fn finish_history(
    owner: NonSend<HostOwner>,
    mut state: ResMut<ChatState>,
    mut fields: Query<(&Field, &mut EditableText)>,
) {
    if state.awaiting.is_empty() {
        return;
    }
    let Some(play) = &owner.play else {
        state.awaiting.clear();
        return;
    };
    let panel = play.link.chat_panel();
    let scope = panel.scope;
    for awaiting in std::mem::take(&mut state.awaiting) {
        if awaiting.generation != owner.generation() {
            continue;
        }
        let accepted = match awaiting.send.completion.accepted() {
            Some(accepted) => accepted,
            None if awaiting.send.scope != scope => false,
            None => {
                state.awaiting.push(awaiting);
                continue;
            }
        };
        if !accepted
            && state.drafts == awaiting.drafts
            // The history of sent lines still has it.
            && panel.console.tab == awaiting.tab
            && panel.console.current == awaiting.channel
            && let Ok((Field::Message, mut text)) = fields.get_mut(awaiting.entity)
            && !editing(&text)
            && text.value() == awaiting.send.retained.as_str()
        {
            set_text(&mut text, &awaiting.submitted);
        }
    }
}
/// Shows the text of an "insert text" key or button in the input, ready to be sent. A chat that
/// was off opens first; its field takes the text a frame later.
pub fn insert_text(
    owner: NonSend<HostOwner>,
    mut fields: Query<(Entity, &Field, &mut EditableText), Without<InteractionDisabled>>,
    mut focus: ResMut<InputFocus>,
) {
    let Some(play) = &owner.play else {
        return;
    };
    if owner.modal_active() {
        return;
    }
    for (entity, field, mut text) in &mut fields {
        if *field == Field::Message
            && let Some(insert) = play.link.take_chat_insert()
        {
            set_text(&mut text, &insert);
            focus.set(entity, FocusCause::Navigated);
        }
    }
}

pub fn install_history(app: &mut App) {
    app.add_systems(PostUpdate, finish_history.after(submission::finish))
        .add_systems(Last, history::save_at_exit);
}
