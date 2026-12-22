use super::super::commands::{Tab, select};
use super::super::{ChatState, Field, HostOwner, set_text};
use super::{answer_composer, enter, message_menu_fixture};
use crate::combat_input::{ChatCompletion, PlayCommand};
use crate::play::{
    Outbox, PlayLink,
    feature_0007_chat::protocol::{bevy_chat_fixture, chat_handoff_fixture, edit_chat_fixture},
    play_channel,
};
use bevy::{prelude::*, text::EditableText, text::TextEdit};
use oteryn_client_ui::chat::ChannelTab;
use oteryn_session::{ChatDisposition, ChatIntent, ChatRoom, ChatRoomSet};
use tokio::sync::mpsc::UnboundedReceiver;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;
const NOTICE: &str = "The channel closed. Unsent text was discarded.";

struct Chat {
    app: App,
    editor: Entity,
    commands: UnboundedReceiver<PlayCommand>,
    outbox: Outbox,
}
impl Chat {
    fn new() -> TestResult<Self> {
        let mut app = message_menu_fixture()?;
        let (link, commands, outbox) = play_channel();
        app.world_mut()
            .non_send_mut::<HostOwner>()
            .play
            .as_mut()
            .ok_or("play")?
            .link = link;
        let editor = app
            .world_mut()
            .query::<(Entity, &Field)>()
            .iter(app.world())
            .find_map(|(entity, field)| (*field == Field::Message).then_some(entity))
            .ok_or("message editor")?;
        app.world_mut()
            .resource_mut::<bevy::input_focus::InputFocus>()
            .set(editor, bevy::input_focus::FocusCause::Navigated);
        let mut chat = Self {
            app,
            editor,
            commands,
            outbox,
        };
        chat.rooms(&[]);
        chat.app.update();
        Ok(chat)
    }
    fn link(&self) -> TestResult<&PlayLink> {
        let owner = self.app.world().non_send::<HostOwner>();
        Ok(&owner.play.as_ref().ok_or("play")?.link)
    }
    /// The server's list of open rooms.
    fn rooms(&self, open: &[ChatRoom]) {
        let mut rooms = ChatRoomSet::default();
        for room in open {
            rooms.insert(*room);
        }
        bevy_chat_fixture(&self.outbox, rooms, Vec::new());
    }
    /// Help is open and selected.
    fn help(&self) -> TestResult {
        self.rooms(&[ChatRoom::Help]);
        let help = Tab::Channel(ChannelTab::Room(ChatRoom::Help));
        select(self.link()?, &help);
        Ok(())
    }
    fn edit(&mut self, edit: impl FnOnce(&mut EditableText)) -> TestResult {
        let world = self.app.world_mut();
        let mut text = world.get_mut::<EditableText>(self.editor).ok_or("editor")?;
        edit(&mut text);
        Ok(())
    }
    fn write(&mut self, value: &str) -> TestResult {
        self.edit(|text| set_text(text, value))?;
        self.app.update();
        Ok(())
    }
    fn text(&self) -> TestResult<String> {
        let text = self.app.world().get::<EditableText>(self.editor);
        Ok(text.ok_or("editor")?.value().to_string())
    }
    /// Shift+Up and Shift+Down.
    fn history(&mut self, older: bool) -> TestResult<String> {
        let world = self.app.world_mut();
        let mut state = world.remove_resource::<ChatState>().ok_or("chat state")?;
        self.edit(|text| state.history.navigate(older, text))?;
        self.app.world_mut().insert_resource(state);
        self.app.update();
        self.text()
    }
    fn sent(&mut self) -> Option<(ChatIntent, ChatCompletion)> {
        std::iter::from_fn(|| self.commands.try_recv().ok()).find_map(|command| match command {
            PlayCommand::ChatComposer(intent, completion) => Some((intent, completion)),
            _ => None,
        })
    }
    /// Enter sends the text and the server accepts it.
    fn says(&mut self, line: &str) -> TestResult {
        enter(&mut self.app)?;
        let sent = self.sent().ok_or("nothing was sent")?;
        assert!(matches!(&sent.0, ChatIntent::Say { text, .. } if text == line));
        answer_composer(&self.app, &sent, ChatDisposition::Ok)?;
        self.app.update();
        Ok(())
    }
}

#[test]
fn a_queued_enter_never_sends_the_draft_of_a_channel_the_server_ended() -> TestResult {
    let mut chat = Chat::new()?;
    // With an edit still queued, Enter waits for the text engine and sends later in the frame.
    // With Help open again, only the count tells the old draft from a new one.
    for (editing, reopened) in [(false, false), (true, false), (false, true), (true, true)] {
        let case = format!("editing: {editing}, reopened: {reopened}");
        chat.help()?;
        chat.app.update();
        chat.write("for Help only")?;
        if editing {
            chat.edit(|text| text.queue_edit(TextEdit::Insert("!".into())))?;
            enter(&mut chat.app)?;
        }
        chat.rooms(&[]);
        assert_eq!(chat.link()?.chat_panel().console.current, None);
        if reopened {
            chat.help()?;
        }
        if !editing {
            enter(&mut chat.app)?;
        }
        chat.app.update();
        chat.app.update();
        assert!(chat.sent().is_none(), "{case}");
        assert_eq!(chat.text()?, "", "{case}");
        let panel = chat.link()?.chat_panel();
        assert_eq!(panel.text, "", "{case}");
        assert_eq!(panel.feedback.as_deref(), Some(NOTICE), "{case}");
        chat.rooms(&[]);
        chat.app.update();
    }
    // The next message is the player's own.
    chat.write("hello all")?;
    chat.says("hello all")
}

#[test]
fn a_scope_handoff_discards_a_channel_draft_and_keeps_a_local_one() -> TestResult {
    // Text typed on a receive-only tab goes to Local Chat.
    for tab in [
        None,
        Some(ChannelTab::ServerLog),
        Some(ChannelTab::Room(ChatRoom::Help)),
    ] {
        let local = tab != Some(ChannelTab::Room(ChatRoom::Help));
        // `closed` counts the channels the server ended before the handoff.
        for (closed, update_first) in [(0, false), (0, true), (1, false), (1, true)] {
            let case = format!("{tab:?}, closed: {closed}, update: {update_first}");
            let mut chat = Chat::new()?;
            for _ in 0..closed {
                chat.help()?;
                chat.app.update();
                chat.rooms(&[]);
                chat.app.update();
            }
            match &tab {
                Some(ChannelTab::Room(_)) => chat.help()?,
                Some(tab) => edit_chat_fixture(chat.link()?, |panel| {
                    panel.console.open_channel(tab.clone());
                }),
                None => {}
            }
            assert_eq!(chat.link()?.chat_panel().console.current, tab);
            chat.app.update();
            chat.write("a draft")?;
            chat_handoff_fixture(chat.link()?);
            chat.rooms(&[ChatRoom::Help]);
            assert_eq!(chat.link()?.chat_panel().console.current, None);
            if update_first {
                chat.app.update();
            }
            // The notice of an earlier close outlives the handoff too.
            let notice = (!local || closed > 0).then_some(NOTICE);
            let feedback = chat.link()?.chat_panel().feedback;
            assert_eq!(feedback.as_deref(), notice, "{case}");
            if local {
                assert_eq!(chat.text()?, "a draft", "{case}");
                chat.says("a draft")?;
            } else {
                enter(&mut chat.app)?;
                chat.app.update();
                assert!(chat.sent().is_none(), "{case}");
                assert_eq!(chat.text()?, "", "{case}");
            }
        }
    }
    Ok(())
}

#[test]
fn a_notice_not_drawn_yet_survives_a_scope_handoff() -> TestResult {
    // The notice comes from the server's close or from a handoff; a second handoff follows.
    for handoff in [false, true] {
        let mut chat = Chat::new()?;
        chat.help()?;
        chat.app.update();
        chat.write("for Help only")?;
        if handoff {
            chat_handoff_fixture(chat.link()?);
        }
        chat.rooms(&[]);
        chat_handoff_fixture(chat.link()?);
        chat.rooms(&[]);
        chat.app.update();
        let feedback = chat.link()?.chat_panel().feedback;
        assert_eq!(feedback.as_deref(), Some(NOTICE), "handoff: {handoff}");
        assert_eq!(chat.text()?, "", "handoff: {handoff}");
    }
    Ok(())
}

#[test]
fn a_line_dropped_by_a_scope_handoff_does_not_block_the_next_one() -> TestResult {
    let mut chat = Chat::new()?;
    chat.write("dropped")?;
    enter(&mut chat.app)?;
    // The handoff drops the queued command, so its completion never finishes.
    assert!(chat.sent().is_some());
    chat_handoff_fixture(chat.link()?);
    chat.rooms(&[]);
    chat.app.update();
    assert_eq!(chat.text()?, "dropped", "the unsent line stays");
    chat.write("next")?;
    chat.says("next")
}

#[test]
fn a_discarded_draft_does_not_come_back_from_the_history() -> TestResult {
    let mut chat = Chat::new()?;
    chat.write("sent before")?;
    chat.says("sent before")?;
    chat.help()?;
    chat.app.update();
    chat.write("for Help only")?;
    assert_eq!(chat.history(true)?, "sent before");
    chat.rooms(&[]);
    chat.app.update();
    assert_eq!(chat.history(false)?, "");
    assert_eq!(chat.history(true)?, "sent before", "the sent lines stay");
    assert_eq!(chat.history(false)?, "");
    Ok(())
}
