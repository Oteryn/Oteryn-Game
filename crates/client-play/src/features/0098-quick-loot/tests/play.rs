pub(super) mod peer {
    include!("peer.rs");
}
struct Selected;
impl crate::play::Stepper for Selected {
    async fn step(
        &mut self,
        _: oteryn_session::StepDirection,
    ) -> Result<oteryn_session::StepOutcome, oteryn_session::SessionError> {
        Err(oteryn_session::SessionError::SessionUnusable)
    }
    async fn serve(&mut self, _: std::time::Duration) -> Result<(), oteryn_session::SessionError> {
        Ok(())
    }
    fn drain(&mut self) -> Vec<oteryn_session::SessionEvent> {
        Vec::new()
    }
    async fn combat(
        &mut self,
        _: crate::combat_input::CombatCommand,
    ) -> Result<crate::combat_input::CombatReport, oteryn_session::SessionError> {
        Err(oteryn_session::SessionError::SessionUnusable)
    }
    async fn logout(
        &mut self,
    ) -> Result<Option<oteryn_session::LogoutResult>, oteryn_session::SessionError> {
        Ok(None)
    }

    fn server_mechanic_selected(&self, _: u32) -> bool {
        true
    }
}
#[test]
fn cp02_0098_quick_loot_scenario() {
    let (link, mut rx, outbox) = crate::play::play_channel();
    assert!(
        !link.quick_loot_action(oteryn_client_ui::quick_loot::Action::Clear(
            oteryn_client_ui::quick_loot::QuickLootFilterMode::Skip
        ))
    );
    outbox.discovery_initialize(&Selected);
    assert!(
        link.quick_loot_action(oteryn_client_ui::quick_loot::Action::Clear(
            oteryn_client_ui::quick_loot::QuickLootFilterMode::Skip
        ))
    );
    assert!(
        matches!(rx.try_recv(), Ok(crate::combat_input::PlayCommand::ServerMechanic(command)) if command.capability == 98 && command.command_type == 114)
    );
}

#[test]
fn cp02_quick_loot_native_session_scenario() -> Result<(), Box<dyn std::error::Error>> {
    use oteryn_client_runtime::server_mechanic::ServerMechanicCommand;
    use oteryn_client_ui::quick_loot::*;
    peer::scenario(|link, push, wait| {
        let request = QuickLootRequest {
            action: QuickLootAction::FilterAdd,
            corpse: None,
            category: None,
            recipient: None,
            recipient_id: None,
            fallback_to_main: false,
            filter_mode: Some(QuickLootFilterMode::Skip),
            filter_definition_ref: Some(42),
        };
        push(peer::Exchange {
            command: ServerMechanicCommand {
                capability: 98,
                command_type: 114,
                payload: encode_quick_loot_request(&request)
                    .map_err(|error| format!("{error:?}"))?,
            },
            payload: encode_quick_loot_result(&QuickLootResult {
                items: vec![],
                committed_corpse_count: None,
            })
            .map_err(|error| format!("{error:?}"))?,
            status: oteryn_session::CommandStatus::Accepted,
        });
        assert!(link.discovery_action(98, 2, &["42".into(), "1".into()], 0));
        wait(&|| link.discovery_panel().loot.confirmed.len() == 1);
        assert!(!link.discovery_action(98, 2, &["0".into(), "1".into()], 0));
        assert_eq!(link.discovery_panel().loot.confirmed.len(), 1);
        Ok(())
    })
}

#[test]
fn cp02_clear_uses_selected_filter_list() -> Result<(), Box<dyn std::error::Error>> {
    let (link, mut rx, outbox) = crate::play::play_channel();
    outbox.discovery_initialize(&Selected);
    assert!(link.discovery_action(98, 4, &["".into(), "2".into()], 0));
    let crate::combat_input::PlayCommand::ServerMechanic(command) = rx.try_recv()? else {
        return Err("wrong command".into());
    };
    let wire = oteryn_client_ui::quick_loot::decode_quick_loot_request(&command.payload)
        .map_err(|error| format!("{error:?}"))?;
    assert_eq!(
        wire.filter_mode,
        Some(oteryn_client_ui::quick_loot::QuickLootFilterMode::Accept)
    );
    Ok(())
}

#[test]
fn cp02_destination_controls_encode_existing_wire_and_reject_invalid_ids()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_client_ui::quick_loot::*;
    let (link, mut rx, outbox) = crate::play::play_channel();
    outbox.discovery_initialize(&Selected);
    assert!(!link.discovery_action(
        98,
        6,
        &["", "1", "1", "1", "2", "bad"].map(str::to_owned),
        0
    ));
    assert!(rx.try_recv().is_err());
    assert!(link.discovery_action(
        98,
        6,
        &["", "1", "1", "1", "2", "01010101010101010101010101010101"].map(str::to_owned),
        0
    ));
    let crate::combat_input::PlayCommand::ServerMechanic(command) = rx.try_recv()? else {
        return Err("wrong command".into());
    };
    let wire = decode_quick_loot_request(&command.payload).map_err(|e| format!("{e:?}"))?;
    assert_eq!(wire.recipient, Some(QuickLootRecipient::GoldPouch));
    assert_eq!(wire.recipient_id, Some([1; 16]));
    assert!(wire.fallback_to_main);
    assert!(link.discovery_panel().loot.confirmed.is_empty());
    outbox.discovery_result(
        98,
        &oteryn_session::GatedCommandResult {
            command_id: 1,
            server_sequence: 1,
            status: oteryn_session::CommandStatus::Rejected,
            payload: vec![],
        },
    );
    assert!(link.discovery_panel().loot.pending.is_none());
    assert!(link.discovery_panel().loot.confirmed.is_empty());
    Ok(())
}
#[test]
fn cp02_shortcuts_are_exclusive_and_session_end_clears_all_panels()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent};
    type Open = fn(&[NormalizedInputEvent]) -> bool;
    let opens: [(u16, Open); 4] = [
        (20, oteryn_client_ui::quick_loot::open_key),
        (12, oteryn_client_ui::inspection::open_key),
        (23, oteryn_client_ui::team_finder::open_key),
        (11, oteryn_client_ui::purchase_history::open_key),
    ];
    for (index, (code, _)) in opens.iter().enumerate() {
        let event = NormalizedInputEvent::Key {
            code: KeyCode::new(*code)?,
            state: ButtonState::Pressed,
            modifiers: Modifiers::one(Modifier::Control).with(Modifier::Alt),
            repeat: false,
        };
        for (other, (_, open)) in opens.iter().enumerate() {
            assert_eq!(open(std::slice::from_ref(&event)), index == other);
        }
    }
    let (link, rx, outbox) = crate::play::play_channel();
    outbox.discovery_initialize(&Selected);
    assert!(link.quick_loot_action(oteryn_client_ui::quick_loot::Action::LootAll));
    outbox.end(oteryn_platform_client::native_login::PublicClass::SessionUnavailable);
    let state = link.discovery_panel();
    assert!(
        !state.loot.selected
            && !state.inspection.selected
            && !state.leader.selected
            && !state.teams.selected
            && !state.history.selected
    );
    assert!(state.loot.pending.is_none());
    outbox.discovery_initialize(&Selected);
    drop(rx);
    assert!(!link.quick_loot_action(oteryn_client_ui::quick_loot::Action::LootAll));
    assert!(link.discovery_panel().loot.pending.is_none());
    assert_eq!(link.discovery_panel().loot.feedback, "Session ended");
    Ok(())
}

#[test]
fn managed_container_reset_uses_the_selected_category_and_existing_wire()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_client_ui::quick_loot::{Action, QuickLootCategory, QuickLootRecipient};
    let (link, mut commands, _) = crate::play::play_channel();
    {
        let mut mailbox = crate::play::mailbox::lock(&link.mailbox);
        mailbox.discovery.loot.selected = true;
        mailbox
            .discovery
            .loot
            .destinations
            .push(Action::Destination {
                category: Some(QuickLootCategory::Gold),
                recipient: QuickLootRecipient::Container,
                id: Some([1; 16]),
                fallback: false,
            });
    }
    assert!(!link.quick_loot_control(8, &[], 0));
    assert!(link.quick_loot_control(7, &[], 0));
    assert!(link.quick_loot_control(8, &[], 0));
    let crate::combat_input::PlayCommand::ServerMechanic(command) = commands.try_recv()? else {
        return Err("wrong command path".into());
    };
    let request = oteryn_client_ui::quick_loot::decode_quick_loot_request(&command.payload)
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(request.category, Some(QuickLootCategory::Gold));
    assert_eq!(request.recipient, Some(QuickLootRecipient::MainContainer));
    assert_eq!(request.recipient_id, None);
    assert!(request.fallback_to_main);
    assert!(!link.quick_loot_control(8, &[], 0));
    Ok(())
}

#[test]
fn t056_loot_notice_filter_preserves_received_result() {
    let (link, _, _) = crate::play::play_channel();
    {
        let mut mailbox = crate::play::mailbox::lock(&link.mailbox);
        mailbox.discovery.loot.selected = true;
        mailbox.discovery.loot.result = Some(oteryn_client_ui::quick_loot::QuickLootResult {
            items: vec![],
            committed_corpse_count: None,
        });
        mailbox.local_preferences.game_window.loot_messages = false;
    }
    assert!(
        !oteryn_client_ui::quick_loot::panel_text(&link.discovery_panel().loot).contains("Looted")
    );
    crate::play::mailbox::lock(&link.mailbox)
        .local_preferences
        .game_window
        .loot_messages = true;
    assert!(
        oteryn_client_ui::quick_loot::panel_text(&link.discovery_panel().loot)
            .contains("Looted 0 of 0")
    );
}

#[test]
fn a_finished_loot_run_posts_one_loot_notice_when_loot_messages_are_on()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_client_ui::chat::{ChannelTab, NoticeScope};
    use oteryn_client_ui::quick_loot::{
        Action, QuickLootItemResult, QuickLootResult, encode_quick_loot_result,
    };
    let (link, _commands, outbox) = crate::play::play_channel();
    outbox.discovery_initialize(&Selected);
    let result = || -> Result<oteryn_session::GatedCommandResult, Box<dyn std::error::Error>> {
        Ok(oteryn_session::GatedCommandResult {
            command_id: 1,
            server_sequence: 1,
            status: oteryn_session::CommandStatus::Accepted,
            payload: encode_quick_loot_result(&QuickLootResult {
                items: vec![
                    QuickLootItemResult {
                        item: [1; 16],
                        accepted: true,
                    },
                    QuickLootItemResult {
                        item: [2; 16],
                        accepted: false,
                    },
                ],
                committed_corpse_count: None,
            })
            .map_err(|e| format!("{e:?}"))?,
        })
    };
    let notices = |link: &crate::play::PlayLink| {
        let mailbox = crate::play::mailbox::lock(&link.mailbox);
        let console = &mailbox.chat.console;
        console
            .notices
            .scoped_text(console.filters, console.display, NoticeScope::LootOnly)
    };
    assert!(link.quick_loot_action(Action::LootAll));
    outbox.discovery_result(98, &result()?);
    assert!(notices(&link).contains("Looted 1 of 2 items"));
    // The Loot tab shows it; a filter edit (which is not a loot run) posts nothing more.
    {
        let mut mailbox = crate::play::mailbox::lock(&link.mailbox);
        mailbox.chat.console.open_channel(ChannelTab::Loot);
    }
    assert!(oteryn_client_ui::chat::panel_text(&link.chat_panel()).contains("Looted 1 of 2 items"));
    assert!(link.quick_loot_action(Action::Clear(
        oteryn_client_ui::quick_loot::QuickLootFilterMode::Skip
    )));
    outbox.discovery_result(98, &result()?);
    assert_eq!(notices(&link).matches("Looted").count(), 1);
    // With loot messages off, a loot run leaves no notice.
    crate::play::mailbox::lock(&link.mailbox)
        .local_preferences
        .game_window
        .loot_messages = false;
    assert!(link.quick_loot_action(Action::LootAll));
    outbox.discovery_result(98, &result()?);
    assert_eq!(notices(&link).matches("Looted").count(), 1);
    Ok(())
}

#[cfg(bevy_shell)]
impl crate::play::Outbox {
    pub fn bevy_team_finder_supported(&self) {
        crate::play::mailbox::lock(&self.0).discovery.teams.selected = true;
    }
}

#[test]
fn quick_loot_result_marks_only_the_unselected_loot_tab_unread()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_client_ui::chat::{ChannelEntry, ChannelTab, ConsoleTab};
    use oteryn_client_ui::quick_loot::{
        Action, QuickLootItemResult, QuickLootResult, encode_quick_loot_result,
    };

    let (link, _commands, outbox) = crate::play::play_channel();
    outbox.discovery_initialize(&Selected);
    for tab in [ChannelTab::ServerLog, ChannelTab::Loot] {
        link.chat_open_entry(&ChannelEntry::Local(tab));
    }
    assert_eq!(link.chat_panel().console.current, Some(ChannelTab::Loot));
    link.chat_console_tab(ConsoleTab::All);
    let response = oteryn_session::GatedCommandResult {
        command_id: 1,
        server_sequence: 1,
        status: oteryn_session::CommandStatus::Accepted,
        payload: encode_quick_loot_result(&QuickLootResult {
            items: vec![QuickLootItemResult {
                item: [1; 16],
                accepted: true,
            }],
            committed_corpse_count: None,
        })
        .map_err(|error| format!("{error:?}"))?,
    };
    crate::play::mailbox::lock(&link.mailbox)
        .chat
        .console
        .filters
        .information = false;
    assert!(link.quick_loot_action(Action::LootAll));
    outbox.discovery_result(98, &response);
    assert!(
        !link
            .chat_panel()
            .console
            .tab_unread(Some(&ChannelTab::Loot))
    );
    crate::play::mailbox::lock(&link.mailbox)
        .chat
        .console
        .filters
        .information = true;
    assert!(link.quick_loot_action(Action::LootAll));
    outbox.discovery_result(98, &response);
    let console = link.chat_panel().console;
    assert!(console.tab_unread(Some(&ChannelTab::Loot)));
    assert!(!console.tab_unread(Some(&ChannelTab::ServerLog)));
    assert!(!console.tab_unread(None));
    Ok(())
}

#[test]
fn cp02_discovery_sets_target_handle_and_v2_flags_from_negotiation() {
    let (link, _rx, outbox) = crate::play::play_channel();
    let panel = link.quick_loot_panel();
    assert!(!panel.handles_selected && !panel.v2_selected);
    outbox.discovery_initialize(&Selected);
    let panel = link.quick_loot_panel();
    assert!(panel.handles_selected && panel.v2_selected);
}

#[test]
fn cp02_target_handle_reply_routes_to_quick_loot_result() -> Result<(), Box<dyn std::error::Error>>
{
    use oteryn_client_runtime::inventory::ItemHandle;
    let (link, mut rx, outbox) = crate::play::play_channel();
    outbox.discovery_initialize(&Selected);
    let handle = ItemHandle::new(42).ok_or("item handle")?;
    assert!(link.quick_loot_action(oteryn_client_ui::quick_loot::Action::Item(handle)));
    let crate::combat_input::PlayCommand::ServerMechanic(command) = rx.try_recv()? else {
        return Err("wrong command".into());
    };
    assert_eq!((command.capability, command.command_type), (799, 6253));
    assert!(link.quick_loot_panel().pending.is_some());
    outbox.discovery_result(
        command.capability,
        &oteryn_session::GatedCommandResult {
            command_id: 1,
            status: oteryn_session::CommandStatus::Rejected,
            server_sequence: 1,
            payload: Vec::new(),
        },
    );
    assert!(link.quick_loot_panel().pending.is_none());
    Ok(())
}

#[cfg(bevy_shell)]
#[test]
fn a_refused_loot_run_shows_the_reason_on_screen() {
    use oteryn_client_ui::quick_loot::{Action, QuickLootFilterMode};
    let refuse = |action: Action, reason: u8| {
        let (link, _rx, outbox) = crate::play::play_channel();
        outbox.discovery_initialize(&Selected);
        assert!(link.quick_loot_action(action));
        outbox.discovery_result(
            98,
            &oteryn_session::GatedCommandResult {
                command_id: 1,
                status: oteryn_session::CommandStatus::Rejected,
                server_sequence: 1,
                payload: vec![8, reason],
            },
        );
        crate::play::mailbox::lock(&link.mailbox)
            .window_notices
            .iter()
            .map(|notice| notice.text.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        refuse(Action::Corpse([1; 16]), 1),
        ["Item is no longer available"]
    );
    assert_eq!(
        refuse(Action::LootAll, 9),
        ["The server is busy. Try again."]
    );
    // The filter window shows its own refusals.
    assert!(refuse(Action::Clear(QuickLootFilterMode::Skip), 9).is_empty());
}
