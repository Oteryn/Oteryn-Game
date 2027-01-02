use super::*;
use oteryn_client_ui::chat::{ChannelTab, ChatPanel};
#[test]
fn outgoing_private_message_targets_recipient() {
    let panel = ChatPanel {
        lines: vec![oteryn_session::ChatLine::Private {
            speaker_name: "Alice".into(),
            text: "hello".into(),
        }],
        recipients: vec![Some("Bob".into())],
        ..default()
    };
    let rows = transcript_rows(&panel);
    let row = rows.iter().find(|row| row.text.contains("To Bob"));
    assert_eq!(row.and_then(RenderedRow::target), Some("Bob"));
    // The own words are never reported as those of the recipient.
    assert_eq!(row.map(RenderedRow::sent), Some(true));
}

#[test]
fn transcript_preserves_entry_boundaries_and_leaves_the_feedback_out() {
    let mut panel = ChatPanel {
        lines: vec![oteryn_session::ChatLine::Private {
            speaker_name: "Alice".into(),
            text: "hello".into(),
        }],
        feedback: Some(String::from("feedback")),
        ..default()
    };
    let texts = |panel: &ChatPanel| {
        transcript_rows(panel)
            .into_iter()
            .map(|row| row.text)
            .collect::<Vec<_>>()
    };
    assert!(texts(&panel).iter().all(|text| !text.contains("feedback")));
    panel.console.current = Some(ChannelTab::Npc);
    panel.console.display.time = false;
    panel.console.npc_log = vec![npc_entry("first", false), npc_entry("second", false)];
    assert_eq!(texts(&panel), ["first\n", "second\n"]);
    use oteryn_client_ui::chat::NoticeClass;
    panel
        .console
        .notices
        .push(NoticeClass::Loot, "first\nstill first", 0);
    panel.console.notices.push(NoticeClass::Loot, "second", 1);
    for time in [false, true] {
        panel.console.display.time = time;
        for tab in [ChannelTab::Loot, ChannelTab::ServerLog] {
            panel.console.current = Some(tab);
            let rows = texts(&panel);
            assert_eq!(rows.len(), 2);
            assert!(rows[0].ends_with("first\nstill first\n"));
            assert!(rows[1].ends_with("second\n"));
        }
    }
    panel.console.current = None;
    let rows = texts(&panel);
    assert!(rows[0].contains("hello"));
    assert!(rows[1].contains("still first"));
    use oteryn_client_ui::chat_channel_participants::{NoticeKind, NoticeLine};
    panel.console.current = Some(ChannelTab::Private(7));
    panel.console.participants.insert(7, vec!["Bob".into()]);
    panel.console.channel_notices.push(NoticeLine {
        serial: 1,
        channel_id: 7,
        kind: NoticeKind::Joined,
        name: "Bob".into(),
    });
    panel.lines.push(oteryn_session::ChatLine::PrivateChannel(
        oteryn_session::PrivateChannelLine {
            channel_id: 7,
            speaker_name: "Alice".into(),
            text: "channel speech".into(),
        },
    ));
    let rows = texts(&panel);
    assert_eq!(
        speech_color(panel.lines.last()),
        Color::srgb_u8(255, 255, 0),
        "a player's channel speaks in the channel yellow"
    );
    assert_eq!(rows.len(), 3);
    assert!(rows[0].contains("Participants"));
    assert!(rows[1].contains("channel speech"));
    assert!(rows[2].contains("has joined"));
}

#[test]
fn private_channel_join_leave_filter_keeps_exclusion_notices() {
    use oteryn_client_ui::chat_channel_participants::{NoticeKind, NoticeLine};
    let mut panel = ChatPanel::default();
    panel.console.current = Some(ChannelTab::Private(7));
    for (serial, kind) in [NoticeKind::Joined, NoticeKind::Left, NoticeKind::Excluded]
        .into_iter()
        .enumerate()
    {
        panel.console.channel_notices.push(NoticeLine {
            serial: serial as u64,
            channel_id: 7,
            kind,
            name: format!("Participant{serial}"),
        });
    }
    panel.console.filters.join_leave = false;
    let text = transcript_rows(&panel)
        .into_iter()
        .map(|row| row.text)
        .collect::<String>();
    assert!(!text.contains("Participant0"));
    assert!(!text.contains("Participant1"));
    assert!(text.contains("Participant2"));
}

#[test]
fn guild_line_colour_follows_speaker_rank() -> Result<(), Box<dyn std::error::Error + Send + Sync>>
{
    use crate::play::feature_0036_chat_guild_room::protocol::wire_tests;
    use bevy::ecs::world::CommandQueue;
    use oteryn_session::test_support::wire::{self, chat};
    use oteryn_session::{ChatLine, GuildChatLine, write_frame};

    wire_tests::scenario(|| async {
        let (link, mut peer, task) = wire_tests::start().await?;
        assert!(link.open_guild_chat());
        let speakers = [
            (1, "Leader", Color::srgb_u8(246, 167, 49)),
            (2, "Vice", Color::srgb_u8(246, 167, 49)),
            (3, "Member", Color::srgb_u8(255, 255, 0)),
            (20, "Custom rank", Color::srgb_u8(255, 255, 0)),
        ];
        for (index, (rank, name, _)) in speakers.into_iter().enumerate() {
            let line = ChatLine::Guild(GuildChatLine {
                guild_id: wire_tests::GUILD_ID,
                rank,
                speaker_name: name.into(),
                text: "Guild hello".into(),
            });
            let sequence = u64::try_from(index)? + 1;
            write_frame(
                &mut peer,
                &wire::encode_state_delta(
                    1,
                    sequence,
                    chat::STATE_DOMAIN_CHAT,
                    sequence,
                    sequence + 1,
                    chat::DELTA_TYPE_CHAT_LINE_V1,
                    &chat::encode_chat_line(&line).map_err(oteryn_session::SessionError::from)?,
                )?,
            )
            .await?;
        }
        wire_tests::wait_for(&link, |panel| panel.lines.len() == speakers.len()).await?;

        let mut world = World::new();
        let mut queue = CommandQueue::default();
        let skins = Skins {
            buttons: source::ButtonImages {
                up: default(),
                down: default(),
            },
            checked: default(),
            unchecked: default(),
            frame: default(),
            inset: default(),
            font: default(),
        };
        let rows = transcript_rows(&link.chat_panel());
        for (_, speaker, expected) in speakers {
            let row = rows
                .iter()
                .find(|row| row.target() == Some(speaker))
                .ok_or("guild speaker missing from transcript")?;
            let entity = message_row(&mut Commands::new(&mut queue, &world), &skins, 1, row);
            queue.apply(&mut world);
            assert_eq!(
                world.get::<TextColor>(entity).map(|colour| colour.0),
                Some(expected),
                "{speaker}"
            );
        }
        drop(link);
        task.await?;
        Ok(())
    })
}

fn npc_entry(text: &str, own: bool) -> oteryn_client_ui::chat::NpcEntry {
    oteryn_client_ui::chat::NpcEntry {
        speaker: String::new(),
        text: text.into(),
        own,
        received: 0,
        position: None,
    }
}

#[test]
fn plain_npc_rows_keep_the_npc_colour_without_keyword_spans() {
    let mut panel = ChatPanel::default();
    panel.console.current = Some(ChannelTab::Npc);
    panel.console.npc_log = vec![npc_entry("hello", false), npc_entry("hi", true)];
    let rows = transcript_rows(&panel);
    assert_eq!(rows[0].ink(), Color::srgb_u8(96, 248, 248));
    // The player's own words to the NPC, `privatePlayerToNpc`.
    assert_eq!(rows[1].ink(), Color::srgb_u8(160, 160, 255));
    assert_eq!(
        speech_color(Some(&oteryn_session::ChatLine::Dropped)),
        Color::srgb_u8(250, 96, 96)
    );
    assert_eq!(
        speech_color(Some(&oteryn_session::ChatLine::System {
            text: "ok".into()
        })),
        Color::srgb_u8(240, 240, 240)
    );
}

#[test]
fn every_message_has_the_colour_measured_in_the_original_console() {
    use oteryn_client_ui::chat::NoticeClass;
    let mut panel = ChatPanel::default();
    panel.console.current = Some(ChannelTab::Npc);
    panel.console.npc_log = vec![npc_entry("hello", false)];
    let rows = transcript_rows(&panel);
    let notice = |class| {
        let mut row = rows[0].clone();
        row.notice = Some(class);
        row.ink()
    };
    let information = Color::srgb_u8(240, 240, 240);
    for (class, colour) in [
        (NoticeClass::Look, Color::srgb_u8(0, 240, 0)),
        (NoticeClass::Warning, Color::srgb_u8(248, 96, 96)),
        (NoticeClass::Event, information),
        (NoticeClass::Status, information),
        (NoticeClass::Store, information),
        // Loot was not seen in the original and keeps its white.
        (NoticeClass::Loot, Color::WHITE),
    ] {
        assert_eq!(notice(class), colour, "{class:?}");
    }
    assert_eq!(KEYWORD, Color::srgb_u8(32, 160, 255));
}
