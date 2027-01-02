use crate::play::{PlayLink, feature_0007_chat::input::ChatSubmission};
use oteryn_client_ui::chat::{ChannelTab, ConsoleTab, Mode};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Tab {
    Fixed(ConsoleTab),
    Channel(ChannelTab),
}

pub fn submit(
    link: &PlayLink,
    generation: u64,
    current: u64,
    mode: Mode,
    text: &str,
    drafts: u64,
) -> Option<ChatSubmission> {
    if generation != current {
        return None;
    }
    link.submit_chat_composer(mode, text, drafts)
}

pub fn select(link: &PlayLink, tab: &Tab) {
    match tab {
        Tab::Fixed(tab) => link.chat_console_tab(*tab),
        Tab::Channel(target) => link.chat_select_channel(target),
    }
}
