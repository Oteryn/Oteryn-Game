use crate::play::{PlayLink, mailbox::lock};
use oteryn_client_ui::chat::ChatPanel;

impl PlayLink {
    #[must_use]
    pub fn chat_panel(&self) -> ChatPanel {
        lock(&self.mailbox).chat.clone()
    }

    #[cfg(bevy_shell)]
    pub fn chat_transcript(&self) -> (ChatPanel, Option<oteryn_session::EntityRef>) {
        let mailbox = lock(&self.mailbox);
        let target = mailbox
            .chat
            .console
            .shows_channel(&oteryn_client_ui::chat::ChannelTab::Npc)
        .then_some(mailbox.dialogue.target)
        .flatten();
        (mailbox.chat.clone(), target)
    }
}

#[cfg(test)]
#[path = "answer_tests.rs"]
mod answer_tests;

#[cfg(any(test, feature = "test-support"))]
#[path = "console_tests.rs"]
mod console_tests;

#[path = "clock.rs"]
pub(in crate::play) mod clock;

#[path = "combat_log.rs"]
pub(in crate::play) mod combat_log;

#[path = "console.rs"]
mod console;

#[cfg(any(test, feature = "test-support"))]
#[path = "filter_tests.rs"]
mod filter_tests;

#[path = "lists.rs"]
pub(in crate::play) mod lists;
