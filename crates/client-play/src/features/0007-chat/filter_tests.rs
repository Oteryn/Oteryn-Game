use crate::play::{mailbox::lock, play_channel};
use oteryn_client_ui::chat::{ConsoleFilters, ConsoleTab, panel_text};
use oteryn_session::{AppliedDelta, ChatLine, ChatRoomSet, ServerMessage, SessionEvent};

#[test]
fn console_filters_route_real_notices_store_results_and_private_tabs()
-> Result<(), Box<dyn std::error::Error>> {
    let (link, _commands, outbox) = play_channel();
    outbox.chat_initialize(true);
    outbox.push(vec![
        SessionEvent::ServerMessage(AppliedDelta {
            server_sequence: 1,
            base_revision: 0,
            new_revision: 1,
            value: ServerMessage::Advance("The ridge event has started.".into()),
        }),
        SessionEvent::ServerMessage(AppliedDelta {
            server_sequence: 2,
            base_revision: 1,
            new_revision: 2,
            value: ServerMessage::StatusText("You are in a safe area.".into()),
        }),
    ]);
    outbox.chat_public_state(
        ChatRoomSet::default(),
        vec![ChatLine::Private {
            speaker_name: "Bryn".into(),
            text: "Meet at the bridge.".into(),
        }],
    );
    outbox.local_chat_result(&oteryn_client_runtime::chat_public_channels::ChatOutcome {
        command_id: 1,
        status: oteryn_session::CommandStatus::Accepted,
        disposition: oteryn_client_runtime::chat_public_channels::ChatDisposition::Muted,
        wait_seconds: 5,
        result_server_sequence: 3,
    });
    outbox.store_initialize(true, false);
    let request = oteryn_client_runtime::cui3::store::StorePurchaseRequest {
        purchase_request_id: [1, 144, 0, 0, 0, 0, 112, 0, 128, 0, 0, 0, 0, 0, 0, 1],
        offer_key: "mount".into(),
        catalog_revision: "rev-7".into(),
        price: 25,
        currency: "coins".into(),
        requested_name: None,
    };
    link.store_request(
        185,
        oteryn_client_runtime::cui3::store::encode_purchase_request(&request)
            .map_err(|e| format!("{e:?}"))?,
    );
    outbox.store_result(
        &oteryn_client_runtime::server_mechanic::ServerMechanicResponse {
            command_id: 2,
            server_sequence: 4,
            status: oteryn_session::CommandStatus::Accepted,
            payload: oteryn_client_runtime::cui3::store::encode_purchase_result(
                &oteryn_client_runtime::cui3::store::StorePurchaseResult {
                    code: oteryn_client_runtime::cui3::store::StorePurchaseCode::OfferUnavailable,
                    order_id: None,
                    operation_id: None,
                },
            )
            .map_err(|e| format!("{e:?}"))?,
        },
    );

    let offer_unavailable =
        "This offer is no longer available. Refresh the Store to see current offers.";
    #[cfg(bevy_shell)]
    assert_eq!(
        link.take_window_notices()
            .pop_back()
            .map(|notice| notice.text)
            .as_deref(),
        Some(offer_unavailable)
    );
    let terms = [
        "ridge event",
        "safe area",
        offer_unavailable,
        "Meet at the bridge",
    ];
    let original = panel_text(&link.chat_panel());
    for term in terms {
        assert!(original.contains(term), "missing {term}: {original}");
    }
    // The client's own refusal stands above the input and not in the log; the Information
    // filter works there.
    assert!(!original.contains("Wait 5 seconds"));
    assert!(
        link.chat_panel()
            .feedback
            .is_some_and(|text| text.contains("Wait 5 seconds"))
    );
    for index in 0..4 {
        let mut filters = ConsoleFilters::default();
        match index {
            0 => filters.events = false,
            1 => filters.status = false,
            2 => filters.store = false,
            _ => filters.private_messages = false,
        };
        lock(&link.mailbox).chat.console.filters = filters;
        let text = panel_text(&link.chat_panel());
        for (other, term) in terms.iter().enumerate() {
            assert_eq!(
                text.contains(term),
                other != index,
                "filter {index}, term {term}"
            );
        }
    }
    lock(&link.mailbox).chat.console.filters = ConsoleFilters {
        private_tab: true,
        ..Default::default()
    };
    assert!(!panel_text(&link.chat_panel()).contains("Meet at the bridge"));
    lock(&link.mailbox).chat.console.select(ConsoleTab::Private);
    assert!(panel_text(&link.chat_panel()).contains("Meet at the bridge"));
    lock(&link.mailbox).chat.console.select(ConsoleTab::All);
    lock(&link.mailbox).chat.console.filters = ConsoleFilters::default();
    assert_eq!(panel_text(&link.chat_panel()), original);
    assert_eq!(link.chat_panel().lines.len(), 1);
    use oteryn_client_runtime::cui3::store::{
        StoreCataloguePage, StoreCatalogueRequest, encode_catalogue_page, encode_catalogue_request,
    };
    link.store_request(
        183,
        encode_catalogue_request(&StoreCatalogueRequest {
            category: "cosmetics".into(),
            page_cursor: String::new(),
        })
        .map_err(|e| format!("{e:?}"))?,
    );
    outbox.store_result(
        &oteryn_client_runtime::server_mechanic::ServerMechanicResponse {
            command_id: 3,
            server_sequence: 5,
            status: oteryn_session::CommandStatus::Accepted,
            payload: encode_catalogue_page(&StoreCataloguePage {
                catalog_revision: "rev-8".into(),
                offers: Vec::new(),
                next_page_cursor: String::new(),
                total_coins: 100,
                transferable_coins: 0,
            })
            .map_err(|e| format!("{e:?}"))?,
        },
    );
    let refreshed = panel_text(&link.chat_panel());
    assert!(refreshed.contains("Store catalogue updated."));
    assert_eq!(refreshed.matches(offer_unavailable).count(), 1);

    Ok(())
}

#[test]
fn applied_console_options_filter_received_notices() {
    let (link, _, outbox) = play_channel();
    outbox.chat_initialize(true);
    outbox.push(vec![SessionEvent::ServerMessage(AppliedDelta {
        server_sequence: 1,
        base_revision: 0,
        new_revision: 1,
        value: ServerMessage::Advance("Festival".into()),
    })]);
    let mut settings = crate::play::SettingsState::new(None);
    assert!(panel_text(&link.chat_panel()).contains("Festival"));
    settings.preferences.console.events = false;
    settings.sync_local_preferences(&link);
    assert!(!panel_text(&link.chat_panel()).contains("Festival"));
}

#[test]
fn private_tab_guild_and_npc_audio_follow_received_message_type()
-> Result<(), Box<dyn std::error::Error>> {
    let (link, _commands, outbox) = play_channel();
    let mut view = crate::play::PlayView::new(oteryn_renderer::TileCoord::new(0, 0), 7, &[])?;
    assert!(oteryn_client_ui::chat::open_conversation(
        &mut lock(&link.mailbox).chat,
        "Friend"
    ));
    let delta = |value| AppliedDelta {
        server_sequence: 1,
        base_revision: 0,
        new_revision: 1,
        value,
    };
    let send = || {
        outbox.push(vec![
            SessionEvent::ChatLine(delta(ChatLine::Private {
                speaker_name: "Friend".into(),
                text: "Hello".into(),
            })),
            SessionEvent::ChatLine(delta(ChatLine::Guild(oteryn_session::GuildChatLine {
                guild_id: [1; 16],
                rank: 1,
                speaker_name: "Leader".into(),
                text: "Meet here".into(),
            }))),
            SessionEvent::NpcConversation(AppliedDelta {
                server_sequence: 3,
                base_revision: 0,
                new_revision: 1,
                value: oteryn_protocol_oteryn::npc_service::NpcConversation {
                    open: None,
                    lines: vec!["Greetings".into()],
                },
            }),
        ])
    };
    let mut prefs = view.preferences().clone();
    prefs.audio.private_without_tab = false;
    view.set_preferences(prefs.clone())?;
    send();
    assert!(view.tick(&link).is_ok());
    assert_eq!(view.take_ui_sounds(), [crate::play::UiSound::Chat; 3]);
    prefs.audio.private = false;
    prefs.audio.npc = false;
    prefs.audio.guild = false;
    view.set_preferences(prefs)?;
    send();
    assert!(view.tick(&link).is_ok());
    assert!(view.take_ui_sounds().is_empty());
    Ok(())
}

#[test]
fn party_loot_routes_to_loot_or_server_log_without_personal_credit() {
    use oteryn_client_ui::chat::ChannelTab;
    use oteryn_protocol_oteryn::zones_nologout::{PartyLootNotice, PartyLootTracker};
    use oteryn_session::analyser_transport::AnalyserItemCount;
    use std::num::{NonZeroU16, NonZeroU32};

    let (link, _commands, outbox) = play_channel();
    outbox.chat_initialize(true);
    lock(&link.mailbox).analyser.selected = true;
    let disabled_xp = "Loot of Rat: 1 × gold coin";
    let enabled_xp = "Loot of Cave Rat: 1 × gold coin";
    let receive = |text: &str, revision, tracker| {
        outbox.push(vec![SessionEvent::ServerMessage(AppliedDelta {
            server_sequence: revision,
            base_revision: revision - 1,
            new_revision: revision,
            value: ServerMessage::PartyLoot(PartyLootNotice {
                dropped_tracker_fragments: 0,
                text: text.into(),
                tracker,
            }),
        })]);
    };
    let open = |tab| {
        lock(&link.mailbox).chat.console.open_channel(tab);
    };
    receive(disabled_xp, 1, None);
    open(ChannelTab::ServerLog);
    assert!(panel_text(&link.chat_panel()).contains(disabled_xp));
    assert!(link.analyser_panel().loot_drops.is_empty());

    open(ChannelTab::Loot);
    receive(
        enabled_xp,
        2,
        Some(PartyLootTracker {
            race: None,
            items: vec![AnalyserItemCount {
                item_type: NonZeroU32::MIN,
                count: NonZeroU16::MIN,
            }],
        }),
    );
    assert!(panel_text(&link.chat_panel()).contains(enabled_xp));
    open(ChannelTab::ServerLog);
    assert!(!panel_text(&link.chat_panel()).contains(enabled_xp));
    let measurements = link.analyser_panel();
    assert_eq!((measurements.gold, measurements.loot_items), (0, 0));
    let tracker = &measurements.reports[oteryn_client_ui::analyser::Tool::LootTracker.key()];
    assert_eq!(tracker.loot_drops.len(), 1);
    assert_eq!(measurements.tracked_loot_receipts, 0);
    #[cfg(bevy_shell)]
    assert_eq!(link.loot_receipt(), 0);

    lock(&link.mailbox)
        .local_preferences
        .game_window
        .loot_messages = false;
    let off_screen = "Loot of Bear: 1 × honeycomb";
    receive(off_screen, 3, None);
    open(ChannelTab::Loot);
    assert!(panel_text(&link.chat_panel()).contains(off_screen));
}

#[test]
fn party_loot_marks_each_hidden_destination_unread() {
    use oteryn_client_ui::chat::ChannelTab;
    use oteryn_protocol_oteryn::zones_nologout::PartyLootNotice;

    for destination in [Some(ChannelTab::Loot), Some(ChannelTab::ServerLog), None] {
        let (link, _commands, outbox) = play_channel();
        outbox.chat_initialize(true);
        {
            let mut mailbox = lock(&link.mailbox);
            let console = &mut mailbox.chat.console;
            console.drop_channel(&ChannelTab::Loot);
            console.drop_channel(&ChannelTab::ServerLog);
            if let Some(tab) = &destination {
                console.open_channel(tab.clone());
            }
            console.open_channel(ChannelTab::Conversation("Other player".into()));
        }
        assert!(!link.chat_panel().console.tab_unread(destination.as_ref()));

        outbox.push(vec![SessionEvent::ServerMessage(AppliedDelta {
            server_sequence: 1,
            base_revision: 0,
            new_revision: 1,
            value: ServerMessage::PartyLoot(PartyLootNotice {
                text: "Loot of Rat: 1 × gold coin".into(),
                tracker: None,
                dropped_tracker_fragments: 0,
            }),
        })]);
        assert!(
            link.chat_panel().console.tab_unread(destination.as_ref()),
            "missing unread indicator for {destination:?}"
        );
    }
}

#[test]
fn party_loot_overflow_preserves_announcements_and_system_sound() {
    use oteryn_protocol_oteryn::zones_nologout::PartyLootNotice;

    let (link, _commands, outbox) = play_channel();
    outbox.chat_initialize(true);
    let receive = |revision, value| {
        outbox.push(vec![SessionEvent::ServerMessage(AppliedDelta {
            server_sequence: revision,
            base_revision: revision - 1,
            new_revision: revision,
            value,
        })]);
    };
    receive(1, ServerMessage::Warning("First announcement".into()));
    for revision in 2..=oteryn_session::MAX_QUEUED_EVENTS as u64 + 2 {
        receive(
            revision,
            ServerMessage::PartyLoot(PartyLootNotice {
                dropped_tracker_fragments: 0,
                text: "Loot of Rat: 1 × gold coin".into(),
                tracker: None,
            }),
        );
    }
    receive(
        oteryn_session::MAX_QUEUED_EVENTS as u64 + 3,
        ServerMessage::Warning("Last announcement".into()),
    );
    let mailbox = lock(&link.mailbox);
    assert_eq!(mailbox.pushed.server_messages.len(), 2);
    assert_eq!(mailbox.ui_sounds.len(), 2);
    drop(mailbox);
    assert!(
        !std::iter::from_fn(|| link.poll())
            .any(|event| matches!(event, crate::play::PlayEvent::Ended(_)))
    );
    let console = panel_text(&link.chat_panel());
    assert!(console.contains("First announcement"));
    assert!(console.contains("Last announcement"));
}

#[test]
fn full_party_loot_notice_is_visible_in_both_chat_destinations()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_client_ui::chat::ChannelTab;
    use oteryn_protocol_oteryn::zones_nologout::{
        PartyLootNotice, decode_party_loot_notice, encode_party_loot_notice,
    };

    let (link, _commands, outbox) = play_channel();
    outbox.chat_initialize(true);
    let text = format!(
        "Loot of Rat: {}1 × final item",
        "1 × exceptionally long item name, ".repeat(36)
    );
    let payload = encode_party_loot_notice(&PartyLootNotice {
        dropped_tracker_fragments: 0,
        text: text.clone(),
        tracker: None,
    })
    .map_err(|error| format!("{error:?}"))?;
    let notice = decode_party_loot_notice(&payload).map_err(|error| format!("{error:?}"))?;
    outbox.push(vec![SessionEvent::ServerMessage(AppliedDelta {
        server_sequence: 1,
        base_revision: 0,
        new_revision: 1,
        value: ServerMessage::PartyLoot(notice),
    })]);
    for tab in [ChannelTab::ServerLog, ChannelTab::Loot] {
        lock(&link.mailbox).chat.console.open_channel(tab);
        assert!(panel_text(&link.chat_panel()).contains(&text));
    }
    Ok(())
}

#[test]
fn first_shared_party_loot_preserves_incomplete_feed_warning() {
    use oteryn_client_ui::analyser::{Tool, protocol::AnalyserFact};
    use oteryn_protocol_oteryn::zones_nologout::{PartyLootNotice, PartyLootTracker};
    use oteryn_session::analyser_transport::AnalyserItemCount;
    use std::num::{NonZeroU16, NonZeroU32};

    let (link, _commands, outbox) = play_channel();
    {
        let mut mailbox = lock(&link.mailbox);
        mailbox.analyser.selected = true;
        mailbox.analyser.open = true;
        mailbox.analyser.tool = Tool::LootTracker;
    }
    outbox.push(vec![SessionEvent::AnalyserFacts(AppliedDelta {
        server_sequence: 1,
        base_revision: 0,
        new_revision: 1,
        value: vec![AnalyserFact::Dropped(NonZeroU32::MIN)],
    })]);
    assert!(
        link.analyser_text()
            .contains("Session feed incomplete: 1 fact(s) dropped")
    );

    outbox.push(vec![SessionEvent::ServerMessage(AppliedDelta {
        server_sequence: 2,
        base_revision: 0,
        new_revision: 1,
        value: ServerMessage::PartyLoot(PartyLootNotice {
            dropped_tracker_fragments: 0,
            text: "Loot of Rat: 1 × gold coin".into(),
            tracker: Some(PartyLootTracker {
                race: None,
                items: vec![AnalyserItemCount {
                    item_type: NonZeroU32::MIN,
                    count: NonZeroU16::MIN,
                }],
            }),
        }),
    })]);
    assert!(
        link.analyser_text()
            .contains("Session feed incomplete: 1 fact(s) dropped")
    );
}

#[test]
fn party_loot_queue_loss_is_visible_only_in_the_tracker() {
    use oteryn_client_ui::analyser::Tool;
    use oteryn_protocol_oteryn::zones_nologout::PartyLootNotice;

    let (link, _commands, outbox) = play_channel();
    {
        let mut mailbox = lock(&link.mailbox);
        mailbox.analyser.selected = true;
        mailbox.analyser.open = true;
        mailbox.analyser.tool = Tool::LootTracker;
    }
    outbox.push(vec![SessionEvent::ServerMessage(AppliedDelta {
        server_sequence: 1,
        base_revision: 0,
        new_revision: 1,
        value: ServerMessage::PartyLoot(PartyLootNotice {
            text: "Loot of Rat: 1 × gold coin".into(),
            tracker: None,
            dropped_tracker_fragments: 2,
        }),
    })]);
    assert!(
        link.analyser_text()
            .contains("Session feed incomplete: 2 fact(s) dropped")
    );
    assert_eq!(link.analyser_panel().dropped, 0);
}

#[test]
fn party_loot_shared_xp_updates_tracker_count_chart_and_selection() {
    use oteryn_client_ui::analyser::Tool;
    use oteryn_protocol_oteryn::zones_nologout::{PartyLootNotice, PartyLootTracker};
    use oteryn_session::analyser_transport::AnalyserItemCount;
    use std::num::{NonZeroU16, NonZeroU32};

    let (link, _commands, outbox) = play_channel();
    {
        let mut mailbox = lock(&link.mailbox);
        let panel = &mut mailbox.analyser;
        panel.selected = true;
        panel.open = true;
        panel.tool = Tool::LootTracker;
        panel.auto_track_value = 5;
        panel.item_info.insert(
            2,
            oteryn_client_runtime::analyser::ItemInfo {
                item_type: 2,
                name: "Gold coin".into(),
                coin_worth: 10,
            },
        );
    }
    outbox.push(vec![SessionEvent::ServerMessage(AppliedDelta {
        server_sequence: 1,
        base_revision: 0,
        new_revision: 1,
        value: ServerMessage::PartyLoot(PartyLootNotice {
            dropped_tracker_fragments: 0,
            text: "Loot of Rat: 1 × item".into(),
            tracker: Some(PartyLootTracker {
                race: None,
                items: vec![
                    AnalyserItemCount {
                        item_type: NonZeroU32::MIN.saturating_add(1),
                        count: NonZeroU16::MIN,
                    },
                    AnalyserItemCount {
                        item_type: NonZeroU32::MIN,
                        count: NonZeroU16::MIN,
                    },
                ],
            }),
        }),
    })]);

    let panel = link.analyser_panel();
    assert_eq!(panel.pending_drop_groups.len(), 1);
    assert_eq!(panel.pending_drop_values.count(), 0);
    assert!(panel.auto_tracked.contains(&2));
    link.analyser_track_item("1", true);
    let panel = link.analyser_panel();
    assert!(panel.loot_tracked.contains(&1));
    let report = panel.reports.get(Tool::LootTracker.key());
    let rows = report.map_or(&panel.loot, |report| &report.loot);
    assert_eq!(rows.get(&1).map(|row| row.count), Some(1));
    assert_eq!(
        rows.get(&1)
            .map(|row| row.history.values(panel.clock.seconds())),
        Some(vec![1])
    );
    assert!(link.analyser_text().contains("1 confirmed items"));
    assert_eq!((panel.gold, panel.loot_items), (0, 0));
    assert!(panel.loot.is_empty());
    assert_eq!(panel.tracked_loot_receipts, 0);
}
