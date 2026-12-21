use super::*;
use crate::chat::{ChannelEntry, dialog_entries, panel_text};
use oteryn_client_runtime::chat_guild_room::GuildChatLine;
use oteryn_client_runtime::chat_public_channels::{ChatLine, ChatRoomSet};

const OWN: [u8; 16] = [1; 16];
const HOST: [u8; 16] = [2; 16];

fn panel() -> ChatPanel {
    let mut panel = ChatPanel {
        selected: true,
        guild_selected: true,
        guild: GuildRoomState::Member {
            guild_id: OWN,
            rank: 1,
            motd: String::new(),
        },
        ..Default::default()
    };
    panel.console.guests.selected = true;
    replace_rooms(
        &mut panel.console,
        vec![GuestRoom {
            guild: HOST,
            name: "Night Watch".into(),
        }],
    );
    panel
}

fn line(guild_id: [u8; 16], rank: u8, text: &str) -> ChatLine {
    ChatLine::Guild(GuildChatLine {
        guild_id,
        rank,
        speaker_name: "Ada".into(),
        text: text.into(),
    })
}

#[test]
fn a_guest_room_and_the_own_guild_keep_their_lines_apart() {
    let mut panel = panel();
    panel.lines = vec![
        line(OWN, GUILD_GUEST_RANK, "at home"),
        line(HOST, 2, "at the host"),
        line([3; 16], 2, "stranger"),
    ];
    panel.recipients = vec![None; 3];
    let entries = dialog_entries(
        None,
        ChatRoomSet::default(),
        true,
        &panel.console.guests.rooms,
        false,
    );
    assert!(entries.contains(&ChannelEntry::Local(ChannelTab::GuildGuest(HOST))));
    panel.console.open_channel(ChannelTab::Guild);
    let own = panel_text(&panel);
    assert!(own.contains("[Guild] Ada (guest): at home"), "{own}");
    assert!(!own.contains("at the host") && !own.contains("stranger"));
    panel.console.open_channel(ChannelTab::GuildGuest(HOST));
    let host = panel_text(&panel);
    assert!(host.contains("[Night Watch] Ada: at the host"), "{host}");
    assert!(!host.contains("at home") && !host.contains("stranger"));
}

#[test]
fn a_guest_line_goes_to_the_selected_room_only() {
    let mut panel = panel();
    panel.text = "hello".into();
    assert_eq!(request(&mut panel), None, "no guest room is selected");
    panel.console.open_channel(ChannelTab::GuildGuest(HOST));
    panel.text = "#w psst".into();
    assert_eq!(request(&mut panel), None, "an inline command wins");
    for refused in [" ".to_owned(), "x".repeat(1_021), "bad\0text".to_owned()] {
        panel.text = refused;
        assert_eq!(request(&mut panel), Some(None));
        assert!(panel.feedback.take().is_some());
    }
    panel.text = "hello".into();
    assert_eq!(request(&mut panel), Some(Some((HOST, "hello".into()))));
    assert_eq!(request(&mut panel), Some(None), "one line at a time");
}

#[test]
fn an_unknown_guild_line_asks_for_the_rooms_again() {
    let mut panel = panel();
    for known in [OWN, HOST] {
        line_received(&mut panel, known);
        assert!(!panel.console.guests.refresh_due);
    }
    line_received(&mut panel, [3; 16]);
    assert!(panel.console.guests.refresh_due);
    panel.console.guests = GuestChats::default();
    line_received(&mut panel, [3; 16]);
    assert!(!panel.console.guests.refresh_due, "not negotiated");
}

#[test]
fn joining_the_host_guild_moves_its_lines_to_the_guild_channel() {
    let mut panel = panel();
    panel.console.open_channel(ChannelTab::GuildGuest(HOST));
    panel.lines = vec![line(HOST, 2, "welcome")];
    panel.recipients = vec![None];
    close_own_guild(&mut panel);
    assert!(room(&panel.console, HOST).is_some(), "still a guest");
    panel.guild = GuildRoomState::Member {
        guild_id: HOST,
        rank: 3,
        motd: String::new(),
    };
    close_own_guild(&mut panel);
    assert!(room(&panel.console, HOST).is_none());
    panel.console.open_channel(ChannelTab::Guild);
    assert!(panel_text(&panel).contains("[Guild] Ada: welcome"));
}

#[test]
fn a_draft_for_an_ended_invitation_never_reaches_another_channel() {
    let mut panel = panel();
    let tab = ChannelTab::GuildGuest(HOST);
    panel.console.open_channel(tab.clone());
    panel.text = "for the guild only".into();
    replace_rooms(&mut panel.console, Vec::new());
    assert_eq!(panel.console.current, Some(tab.clone()));
    assert_eq!(request(&mut panel), Some(None));
    assert!(panel.feedback.is_some() && !panel.pending);
    // The tab closes with the next room list after the player left it.
    panel.console.open_channel(ChannelTab::Guild);
    replace_rooms(&mut panel.console, Vec::new());
    assert!(!panel.console.channels.contains(&tab));
}
