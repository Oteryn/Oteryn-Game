use crate::play::{Outbox, mailbox::lock};
impl Outbox {
    pub(in crate::play) fn chat_initialize(&self, selected: bool) {
        lock(&self.0).chat.selected = selected;
    }
    pub(in crate::play) fn local_chat_result(&self, outcome: &oteryn_session::ChatOutcome) {
        oteryn_client_ui::chat::apply_result(&mut lock(&self.0).chat, outcome);
    }
}

/// Seeds server-owned chat state for shared frontend caller tests only.
#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
pub fn bevy_chat_fixture(
    outbox: &Outbox,
    rooms: oteryn_session::ChatRoomSet,
    lines: Vec<oteryn_session::ChatLine>,
) {
    outbox.chat_initialize(true);
    outbox.chat_public_state(rooms, lines);
}

/// Moves the chat to another scope, such as a house or a boss instance.
#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
pub fn chat_handoff_fixture(link: &crate::play::PlayLink) {
    lock(&link.mailbox).reset_scope_state();
}

#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
pub fn edit_chat_fixture(
    link: &crate::play::PlayLink,
    edit: impl FnOnce(&mut oteryn_client_ui::chat::ChatPanel),
) {
    edit(&mut lock(&link.mailbox).chat);
}

#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
impl crate::play::PlayLink {
    pub fn bevy_chat_result(
        &self,
        intent: &oteryn_session::ChatIntent,
        completion: Option<&crate::combat_input::ChatCompletion>,
        outcome: &oteryn_session::ChatOutcome,
    ) {
        let outbox = Outbox(self.mailbox.clone());
        if let Some(completion) = completion {
            outbox.chat_composer_result(intent, completion, outcome);
        } else {
            outbox.chat_result(intent, outcome);
        }
    }
}
