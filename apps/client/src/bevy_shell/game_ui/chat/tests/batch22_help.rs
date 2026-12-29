//! The key of the Help channel, on a real session.
use super::{
    super::*,
    batch9_channels::{console, tab},
};
use crate::bevy_shell::click_harness::{SIZES, TestResult, scenario};
use commands::Tab;
use oteryn_client_ui::chat::ChannelTab;
use oteryn_session::test_support::wire::chat::{
    self, ChatDisposition, ChatIntent, ChatIntentResult, ChatRoom, ChatRoomSet,
};

/// Our default key; the reference has the same action on Ctrl+H.
const HELP_KEY: &str = "CTRL+T";

#[test]
fn the_help_key_asks_for_the_help_channel_and_shows_its_tab() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = console(size, &[6, chat::CAPABILITY_CHAT_V1], ChatRoomSet::default())?;
            let help = ChannelTab::Room(ChatRoom::Help);
            let help_tab = Tab::Channel(help.clone());
            assert!(tab(&mut live.client.app, &help_tab).is_none());

            live.client.press_chord(HELP_KEY)?;
            let intent = chat::encode_chat_intent(&ChatIntent::OpenRoom(ChatRoom::Help))
                .map_err(|error| format!("{error:?}"))?;
            live.server
                .command(1, chat::COMMAND_TYPE_CHAT_INTENT, &intent)?;
            let agreed = chat::encode_chat_intent_result(&ChatIntentResult {
                disposition: ChatDisposition::Ok,
                wait_seconds: 0,
            })
            .map_err(|error| format!("{error:?}"))?;
            live.server.accept(1, &agreed)?;
            let mut rooms = ChatRoomSet::default();
            rooms.insert(ChatRoom::Help);
            live.server.push(
                chat::STATE_DOMAIN_CHAT,
                0,
                chat::DELTA_TYPE_CHAT_ROOMS_V1,
                &chat::encode_chat_rooms(rooms),
            )?;
            live.client
                .shown("the Help tab", |app| tab(app, &help_tab))?;
            assert_eq!(live.client.link()?.chat_panel().console.current, Some(help));
        }
        Ok(())
    })
}
