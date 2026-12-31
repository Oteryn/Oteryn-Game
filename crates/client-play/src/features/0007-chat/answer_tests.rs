//! What the player sees of the server's answers while other lines and windows wait for theirs.
use crate::play::play_channel;
use oteryn_session::{ChatLine, ChatRoomSet, CommandStatus};

fn chat_answer(disposition: oteryn_session::ChatDisposition) -> oteryn_session::ChatOutcome {
    oteryn_session::ChatOutcome {
        command_id: 1,
        status: CommandStatus::Accepted,
        disposition,
        wait_seconds: 9,
        result_server_sequence: 1,
    }
}

#[test]
fn each_of_two_quick_channel_lines_shows_its_refusal() {
    use oteryn_client_runtime::chat_private_channel::PrivateChannelIntent;
    use oteryn_session::{ChatDisposition, ChatIntent, ChatRoom};
    let room = ChatIntent::Room {
        room: ChatRoom::Help,
        text: "hello".into(),
    };
    let private = ChatIntent::PrivateChannel(PrivateChannelIntent::Say {
        channel_id: 100,
        text: "hello".into(),
    });
    for intent in [room, private] {
        for order in [
            [ChatDisposition::Ok, ChatDisposition::Exhausted],
            [ChatDisposition::Exhausted, ChatDisposition::Ok],
        ] {
            let (link, _commands, outbox) = play_channel();
            {
                // Another window waits for its own answer and holds a refused draft.
                let mut mailbox = crate::play::mailbox::lock(&link.mailbox);
                mailbox.chat.pending = true;
                mailbox.chat_public.text = "hello".into();
                mailbox.chat_public.pending = true;
                mailbox.chat_private.pending = true;
                mailbox.chat_private.pending_intent =
                    Some(oteryn_client_ui::chat_private_channel::Intent::Invite);
            }
            for disposition in order {
                outbox.chat_composer_result(
                    &intent,
                    &crate::combat_input::ChatCompletion::default(),
                    &chat_answer(disposition),
                );
            }
            let mailbox = crate::play::mailbox::lock(&link.mailbox);
            assert_eq!(
                mailbox.chat.feedback.as_deref(),
                Some("Wait 9 seconds before speaking")
            );
            assert!(!mailbox.chat.pending);
            assert_eq!(mailbox.chat_public.text, "hello");
            assert!(mailbox.chat_public.pending && mailbox.chat_private.pending);
            assert!(mailbox.chat_private.pending_intent.is_some());
        }
    }
}

#[test]
fn a_refused_invitation_from_a_menu_reaches_the_console() {
    use oteryn_client_runtime::chat_private_channel::PrivateChannelIntent;
    use oteryn_session::{ChatDisposition, ChatIntent};
    for command in [
        PrivateChannelIntent::Invite { name: "Ada".into() },
        PrivateChannelIntent::Exclude { name: "Ada".into() },
    ] {
        let (link, _commands, outbox) = play_channel();
        outbox.chat_result(
            &ChatIntent::PrivateChannel(command),
            &chat_answer(ChatDisposition::NotOnline),
        );
        assert_eq!(
            link.chat_panel().feedback.as_deref(),
            Some("The named player is not online")
        );
    }
}

#[test]
fn an_ignored_player_stays_out_of_the_public_channel_window() {
    use oteryn_client_ui::chat::CommunicationList;
    let (link, _commands, outbox) = play_channel();
    outbox.chat_initialize(true);
    outbox.chat_public_initialize(true, Some((ChatRoomSet::default(), Vec::new())));
    link.chat_communication(Some(CommunicationList::Ignore), "Alice", true);
    let line = |name: &str| ChatLine::Room {
        room: oteryn_session::ChatRoom::World,
        speaker_name: name.into(),
        text: "hello".into(),
    };
    outbox.chat_public_state(ChatRoomSet::default(), vec![line("Alice"), line("Bob")]);
    let mailbox = crate::play::mailbox::lock(&link.mailbox);
    assert_eq!(mailbox.chat_public.lines, [line("Bob")]);
}

#[test]
fn a_server_log_line_keeps_the_chosen_voice() -> Result<(), Box<dyn std::error::Error>> {
    use oteryn_client_ui::chat::{ChannelEntry, ChannelTab, Mode};
    use oteryn_session::{ChatIntent, ChatSpeechMode};
    let (link, mut commands, outbox) = play_channel();
    outbox.chat_initialize(true);
    link.chat_open_entry(&ChannelEntry::Local(ChannelTab::ServerLog));
    link.chat_text("quiet".into());
    while commands.try_recv().is_ok() {}
    link.chat_request(Mode::Whisper, "");
    let sent = std::iter::from_fn(|| commands.try_recv().ok()).find_map(|command| match command {
        crate::combat_input::PlayCommand::ChatPublic(intent) => Some(intent),
        _ => None,
    });
    assert_eq!(
        sent,
        Some(ChatIntent::Say {
            mode: ChatSpeechMode::Whisper,
            text: "quiet".into(),
        })
    );
    Ok(())
}

#[test]
fn a_reply_to_an_npc_is_not_spoken_after_a_handoff() {
    use oteryn_client_ui::chat::{ChannelEntry, ChannelTab, CommunicationList};
    for talking in [false, true] {
        let (link, _commands, outbox) = play_channel();
        outbox.chat_initialize(true);
        link.chat_open_entry(&ChannelEntry::Local(ChannelTab::Npc));
        link.chat_communication(Some(CommunicationList::Ignore), "Alice", true);
        let mut mailbox = crate::play::mailbox::lock(&link.mailbox);
        mailbox.dialogue.open = talking;
        mailbox.dialogue.target = talking.then_some(oteryn_session::EntityRef {
            identity: [3; 16],
            generation: 1,
        });
        let drafts = mailbox.chat.console.drafts;
        mailbox.reset_scope_state();
        assert_eq!(
            mailbox.chat.console.drafts != drafts,
            talking,
            "the editor drops exactly the text meant for the NPC"
        );
        assert!(
            mailbox.chat.console.communication.ignored.contains("Alice"),
            "a private line of the handoff is judged by the player's lists"
        );
    }
}
