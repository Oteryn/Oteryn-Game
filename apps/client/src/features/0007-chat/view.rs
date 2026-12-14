use crate::play::{PlayLink, mailbox::lock};
use oteryn_client_ui::chat::ChatPanel;

#[cfg(bevy_shell)]
pub(crate) fn transcript_notice_scope(
    console: &oteryn_client_ui::chat::Console,
) -> Option<oteryn_client_ui::chat::NoticeScope> {
    use oteryn_client_ui::chat::{ChannelTab, ConsoleTab, NoticeScope};
    if !console.show_server_messages {
        return None;
    }
    let combined = NoticeScope::Combined {
        loot_tab_open: console.channels.contains(&ChannelTab::Loot),
    };
    match &console.current {
        Some(ChannelTab::Loot) => Some(NoticeScope::LootOnly),
        Some(ChannelTab::ServerLog) => Some(combined),
        None if console.tab == ConsoleTab::All && console.show_messages => Some(combined),
        _ => None,
    }
}

impl PlayLink {
    #[must_use]
    pub fn chat_panel(&self) -> ChatPanel {
        lock(&self.mailbox).chat.clone()
    }

    #[cfg(bevy_shell)]
    pub(crate) fn chat_transcript(&self) -> (ChatPanel, Option<oteryn_session::EntityRef>) {
        let mailbox = lock(&self.mailbox);
        let target = (mailbox.chat.console.current == Some(oteryn_client_ui::chat::ChannelTab::Npc))
            .then_some(mailbox.dialogue.target)
            .flatten();
        (mailbox.chat.clone(), target)
    }
}


#[cfg(test)]
#[path = "console_tests.rs"]
mod console_tests;

#[path = "console.rs"]
mod console;

#[cfg(test)]
#[path = "filter_tests.rs"]
mod filter_tests;

#[path = "lists.rs"]
pub(in crate::play) mod lists;
