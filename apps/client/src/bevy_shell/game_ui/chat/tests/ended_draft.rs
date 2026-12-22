use super::super::commands::{Tab, select};
use super::{enter, message_menu_fixture};
use crate::{combat_input::PlayCommand, play::play_channel};
use oteryn_client_ui::chat::ChannelTab;
use oteryn_session::{ChatIntent, ChatRoom, ChatRoomSet};

fn chat_link(
    app: &bevy::prelude::App,
) -> Result<&crate::play::PlayLink, Box<dyn std::error::Error>> {
    let owner = app.world().non_send::<super::super::HostOwner>();
    Ok(&owner.play.as_ref().ok_or("play")?.link)
}

#[test]
fn a_queued_enter_never_sends_the_draft_of_a_channel_the_server_ended()
-> Result<(), Box<dyn std::error::Error>> {
    use super::super::{Field, HostOwner, set_text};
    use crate::play::feature_0007_chat::protocol::bevy_chat_fixture;
    use bevy::{prelude::*, text::EditableText, text::TextEdit};
    let mut app = message_menu_fixture()?;
    let (link, mut commands, outbox) = play_channel();
    let mut rooms = ChatRoomSet::default();
    rooms.insert(ChatRoom::Help);
    let help = Tab::Channel(ChannelTab::Room(ChatRoom::Help));
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .play
        .as_mut()
        .ok_or("play")?
        .link = link;
    let mut sent = || {
        std::iter::from_fn(|| commands.try_recv().ok()).find_map(|command| match command {
            PlayCommand::ChatComposer(intent, _) => Some(intent),
            _ => None,
        })
    };
    let editor = app
        .world_mut()
        .query::<(Entity, &Field)>()
        .iter(app.world())
        .find_map(|(entity, field)| (*field == Field::Message).then_some(entity))
        .ok_or("message editor")?;
    // With an edit still queued, Enter waits for the text engine and sends later in the frame.
    for editing in [false, true] {
        bevy_chat_fixture(&outbox, rooms, Vec::new());
        select(chat_link(&app)?, &help);
        app.update();
        let mut text = app
            .world_mut()
            .get_mut::<EditableText>(editor)
            .ok_or("editor")?;
        set_text(&mut text, "for Help only");
        app.update();
        if editing {
            app.world_mut()
                .get_mut::<EditableText>(editor)
                .ok_or("editor")?
                .queue_edit(TextEdit::Insert("!".into()));
        }
        app.world_mut()
            .resource_mut::<bevy::input_focus::InputFocus>()
            .set(editor, bevy::input_focus::FocusCause::Navigated);
        if editing {
            enter(&mut app)?;
        }
        bevy_chat_fixture(&outbox, ChatRoomSet::default(), Vec::new());
        assert_eq!(chat_link(&app)?.chat_panel().console.current, None);
        enter(&mut app)?;
        app.update();
        app.update();
        assert_eq!(sent(), None, "editing: {editing}");
        let text = app.world().get::<EditableText>(editor).ok_or("editor")?;
        assert_eq!(text.value(), "", "editing: {editing}");
        assert_eq!(chat_link(&app)?.chat_panel().text, "");
    }
    // The next message is the player's own.
    let mut text = app
        .world_mut()
        .get_mut::<EditableText>(editor)
        .ok_or("editor")?;
    set_text(&mut text, "hello all");
    app.update();
    enter(&mut app)?;
    app.update();
    assert!(matches!(sent(), Some(ChatIntent::Say { text, .. }) if text == "hello all"));
    Ok(())
}
