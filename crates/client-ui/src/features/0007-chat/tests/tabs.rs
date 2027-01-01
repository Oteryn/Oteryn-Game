use super::*;

#[test]
fn server_notice_switch_covers_combined_local_and_private_channel_views() {
    use crate::chat_channel_participants::{NoticeKind, NoticeLine};
    let mut panel = ChatPanel::default();
    panel
        .console
        .notices
        .push(NoticeClass::Status, "safe area", 1);
    panel
        .console
        .notices
        .push(NoticeClass::Loot, "gold coin", 2);
    panel.console.channel_notices.push(NoticeLine {
        serial: 1,
        channel_id: 7,
        kind: NoticeKind::Joined,
        name: "Bryn".into(),
    });
    panel.lines = vec![ChatLine::Private {
        speaker_name: "Bryn".into(),
        text: "player line".into(),
    }];
    assert!(panel_text(&panel).contains("safe area"));
    panel.console.show_server_messages = false;
    assert!(panel_text(&panel).contains("player line"));
    assert!(!panel_text(&panel).contains("safe area"));
    for tab in [ChannelTab::ServerLog, ChannelTab::Loot] {
        panel.console.current = Some(tab);
        assert!(!panel_text(&panel).contains("safe area"));
        assert!(!panel_text(&panel).contains("gold coin"));
        panel.console.show_server_messages = true;
        assert!(panel_text(&panel).contains("gold coin"));
        panel.console.show_server_messages = false;
    }
    panel.console.current = Some(ChannelTab::Private(7));
    assert!(!panel_text(&panel).contains("Bryn"));
    panel.console.show_server_messages = true;
    assert!(panel_text(&panel).contains("Bryn"));
}

#[test]
fn dismissed_oldest_line_preserves_remaining_receipt_metadata_after_publish() {
    let old = ChatLine::Private {
        speaker_name: "Bryn".into(),
        text: "old".into(),
    };
    let retained = ChatLine::Private {
        speaker_name: "Cy".into(),
        text: "retained".into(),
    };
    let incoming = ChatLine::Private {
        speaker_name: "Dana".into(),
        text: "new".into(),
    };
    let mut metadata = Metadata::default();
    let display = ConsoleDisplay {
        time: true,
        seconds: true,
        ..Default::default()
    };
    metadata.observe(&[old], 1);
    metadata.observe(
        &[
            ChatLine::Private {
                speaker_name: "Bryn".into(),
                text: "old".into(),
            },
            retained.clone(),
        ],
        2,
    );
    metadata.observe(std::slice::from_ref(&retained), 3);
    assert_eq!(metadata.prefix(display, 0), "00:00:02 ");
    metadata.observe(&[retained, incoming], 4);
    assert_eq!(metadata.prefix(display, 0), "00:00:02 ");
    assert_eq!(metadata.prefix(display, 1), "00:00:04 ");
}

#[test]
fn disabled_private_tabs_consume_sequences_without_replaying_them() {
    let mut panel = ChatPanel::default();
    panel.lines.push(ChatLine::Private {
        speaker_name: "Bryn".into(),
        text: "hello".into(),
    });
    let extras = ChatExtras {
        sequences: Some(vec![Some(1)]),
        recipients: Some(vec![None]),
        ..Default::default()
    };
    panel.console.filters.auto_private_tabs = false;
    panel.apply_extras("", None, extras.clone());
    assert!(panel.console.channels.is_empty());
    panel.console.filters.auto_private_tabs = true;
    panel.apply_extras("", None, extras);
    assert!(panel.console.channels.is_empty());
}

#[test]
fn a_confirmed_room_leaves_the_player_on_the_tab_chosen_meanwhile() {
    use oteryn_client_runtime::chat_public_channels::{ChatRoom, ChatRoomSet};
    let help = ChannelTab::Room(ChatRoom::Help);
    let ada = ChannelTab::Conversation("Ada".into());
    let mut rooms = ChatRoomSet::default();
    rooms.insert(ChatRoom::Help);
    for (chosen, background, selected) in [
        (false, false, Some(help.clone())),
        (true, false, Some(ada.clone())),
        (false, true, None),
    ] {
        let mut chat = ChatPanel {
            selected: true,
            ..Default::default()
        };
        let mut public = chat.clone();
        assert!(open_help(&mut chat, &mut public).is_some());
        if background {
            chat.console.await_in_background();
        }
        if chosen {
            assert!(open_conversation(&mut chat, "Ada"));
        }
        chat.console.sync_rooms(rooms);
        assert_eq!(chat.console.current, selected);
        assert!(chat.console.channels.contains(&help));
        assert!(chat.console.focus.is_none());
    }
}
