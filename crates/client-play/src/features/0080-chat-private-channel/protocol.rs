use crate::play::{Outbox, Stepper, mailbox::lock};
use oteryn_session::{ChatIntent, ChatOutcome};
impl Outbox {
    pub(in crate::play) fn chat_private_publish<T: Stepper>(&self, session: &T) {
        let (selected, list) = session.chat_private_state();
        let mut mailbox = lock(&self.0);
        mailbox.chat_private.selected = selected;
        let lines = session
            .chat_state()
            .map_or_else(Vec::new, |(_, lines)| lines);
        let lines = mailbox.chat.console.metadata.accepted(lines);
        oteryn_client_ui::chat_private_channel::replace_state(
            &mut mailbox.chat_private,
            list,
            lines,
        );
        let list = mailbox.chat_private.list.clone();
        mailbox.chat.console.sync_private(list.as_ref());
        mailbox.chat.discard_ended_draft();
    }
    /// A new session counts its sequences and notices from the start.
    pub(in crate::play) fn chat_extras_reset(&self) {
        lock(&self.0).chat.console.reset_extensions();
    }
    /// Hands the console the extensions of the chat capabilities the session selected.
    pub(in crate::play) fn chat_extras_publish<T: Stepper>(&self, session: &T) {
        let extras = session.chat_extras();
        let mut mailbox = lock(&self.0);
        let own = mailbox.party.own_character_name.clone();
        let list = mailbox.chat_private.list.clone();
        mailbox.chat.apply_extras(&own, list.as_ref(), extras);
    }
    pub(in crate::play) fn chat_private_result(
        &self,
        intent: &ChatIntent,
        outcome: &ChatOutcome,
    ) -> bool {
        use oteryn_client_runtime::chat_private_channel::PrivateChannelIntent;
        use oteryn_client_ui::chat_private_channel::Intent;
        let ChatIntent::PrivateChannel(command) = intent else {
            return false;
        };
        let (pending, channel) = match command {
            PrivateChannelIntent::Join { channel_id } => (Some(Intent::Join), Some(*channel_id)),
            PrivateChannelIntent::Leave { channel_id } => (Some(Intent::Leave), Some(*channel_id)),
            _ => (None, None),
        };
        let mut mailbox = lock(&self.0);
        if let PrivateChannelIntent::Say { channel_id, text } = command
            && matches!(
                outcome.status,
                oteryn_session::CommandStatus::Accepted
                    | oteryn_session::CommandStatus::DuplicateReplay
            )
            && outcome.disposition == oteryn_session::ChatDisposition::Ok
            && mailbox.chat_private.pending_intent == Some(Intent::Send)
            && mailbox.chat_private.channel == Some(*channel_id)
            && mailbox.chat_private.text == *text
        {
            mailbox.chat_private.text.clear();
        }
        // A line sent from the console leaves the operation of the channel window waiting.
        let answers_window = !matches!(command, PrivateChannelIntent::Say { .. })
            || mailbox
                .chat_private
                .pending_intent
                .is_none_or(|waiting| waiting == Intent::Send);
        if answers_window {
            oteryn_client_ui::chat_private_channel::apply_result(
                &mut mailbox.chat_private,
                outcome,
            );
        }
        oteryn_client_ui::chat::private_result(&mut mailbox.chat, pending, channel, outcome);
        if matches!(
            command,
            PrivateChannelIntent::Join { .. }
                | PrivateChannelIntent::Create
                | PrivateChannelIntent::Leave { .. }
                | PrivateChannelIntent::Invite { .. }
                | PrivateChannelIntent::Exclude { .. }
        ) && let Some(feedback) = &mailbox.chat_private.feedback
        {
            mailbox.chat.feedback = Some(feedback.clone());
        }
        // A line sent from a private-channel tab of the console ends its pending state too.
        if mailbox.chat.pending && matches!(command, PrivateChannelIntent::Say { .. }) {
            oteryn_client_ui::chat::apply_result(&mut mailbox.chat, outcome);
        }
        true
    }
}

#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
#[path = "tests/listed_rooms.rs"]
mod listed_rooms;
