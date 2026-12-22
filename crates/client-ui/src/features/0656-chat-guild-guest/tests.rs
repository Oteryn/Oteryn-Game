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
    for refused in [
        " ".to_owned(),
        "x".repeat(256),
        format!("{}x", " ".repeat(1_020)),
        "bad\0text".to_owned(),
        "two\nlines".to_owned(),
        "hidden\u{85}".to_owned(),
    ] {
        panel.text = refused;
        assert_eq!(request(&mut panel), Some(None));
        assert!(panel.feedback.take().is_some());
    }
    panel.text = "hello".into();
    assert_eq!(request(&mut panel), Some(Some((HOST, "hello".into()))));
    assert_eq!(request(&mut panel), Some(None), "one line at a time");
    panel.pending = false;
    panel.text = format!(" {} ", "ż".repeat(255));
    assert!(
        matches!(request(&mut panel), Some(Some(_))),
        "{:?}",
        panel.feedback
    );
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
    panel.text = "thanks".into();
    panel.lines = vec![line(HOST, 2, "welcome")];
    panel.recipients = vec![None];
    close_own_guild(&mut panel);
    assert!(room(&panel.console, HOST).is_some(), "still a guest");
    panel.guild = GuildRoomState::Member {
        guild_id: HOST,
        rank: 3,
        motd: "Raid at eight".into(),
    };
    close_own_guild(&mut panel);
    assert!(room(&panel.console, HOST).is_none());
    // The selected guest tab hands over to the guild channel, with the draft for the same guild.
    assert_eq!(panel.console.current, Some(ChannelTab::Guild));
    assert_eq!(panel.console.channels, [ChannelTab::Guild]);
    assert!(panel.guild_open);
    assert_eq!(panel.text, "thanks");
    assert_eq!(panel.guild_motd_notice.as_deref(), Some("Raid at eight"));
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
    // The tab closes as soon as the player leaves it, whichever tab comes next.
    let mut fixed = panel.console.clone();
    fixed.select(crate::chat::ConsoleTab::All);
    assert!(fixed.current.is_none() && !fixed.channels.contains(&tab));
    panel.console.open_channel(ChannelTab::Guild);
    assert_eq!(panel.console.channels, [ChannelTab::Guild]);
}

#[test]
fn an_open_invitation_keeps_its_tab_when_the_player_looks_elsewhere() {
    let mut panel = panel();
    let tab = ChannelTab::GuildGuest(HOST);
    panel.console.open_channel(tab.clone());
    panel.console.open_channel(ChannelTab::Guild);
    panel.console.select(crate::chat::ConsoleTab::All);
    assert!(panel.console.channels.contains(&tab));
}

#[test]
fn the_first_line_of_a_new_invitation_leaves_the_own_guild_tab_read() {
    let mut panel = panel();
    panel.console.open_channel(ChannelTab::Guild);
    panel.console.open_channel(ChannelTab::ServerLog);
    let mut hear = |guild: [u8; 16]| {
        line_received(&mut panel, guild);
        panel.console.receive_line(&line(guild, 2, "hello"), "Me");
        (
            panel.console.tab_unread(Some(&ChannelTab::Guild)),
            panel.console.tab_unread(None),
        )
    };
    assert_eq!(hear([3; 16]), (false, true));
    assert_eq!(hear(OWN), (true, true));
}

#[test]
fn a_refused_room_list_keeps_the_rooms_and_is_read_again_a_few_times() {
    let mut panel = panel();
    let console = &mut panel.console;
    let mut now = Instant::now();
    console.guests.refresh();
    for _ in 0..=MAX_RETRIES {
        assert!(console.guests.take_refresh(now));
        assert!(!console.guests.take_refresh(now), "one read at a time");
        rooms_result(console, None, now);
        assert!(room(console, HOST).is_some());
        assert!(!console.guests.take_refresh(now), "not at once");
        now += RETRY_DELAY;
    }
    assert!(!console.guests.take_refresh(now), "the retries are bounded");
    // The next hint starts over, and an answer ends the retries.
    console.guests.refresh();
    assert!(console.guests.take_refresh(now));
    rooms_result(console, None, now);
    now += RETRY_DELAY;
    assert!(console.guests.take_refresh(now));
    rooms_result(console, Some(Vec::new()), now);
    assert!(room(console, HOST).is_none());
    assert!(!console.guests.take_refresh(now + RETRY_DELAY));
}
